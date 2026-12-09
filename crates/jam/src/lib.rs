//! Redarea comună pe acest calculator: traduce starea camerei (coada +
//! ancora primite de la server) în comenzi pentru motorul audio local.
//!
//! - **Waiting**: căutăm piesa în biblioteca locală (după hash, apoi după
//!   titlu + artist + durată). Dacă o avem, o încărcăm în pauză și, când
//!   motorul audio confirmă (`Prepared`), răspundem serverului `Ready`.
//!   Dacă nu o avem, răspundem imediat „lipsește" și stăm pe mut.
//! - **Redare / pauză / seek**: traducem `at_server_ms` în momentul local cu
//!   ceasul sincronizat (`natrix-net`) și programăm motorul audio exact atunci.
//! - Preîncărcăm piesa următoare din coadă.
//!
//! Nu se transferă niciun fișier: fiecare ascultă propria copie.

use natrix_audio::{AudioHandle, Command, QueueItem as AudioItem, Scheduled};
use natrix_library::{Library, LibraryTrack};
use natrix_net::{ConnectionStatus, NetClient, RoomRequest};
use natrix_protocol::{QueueItem, RoomPlayback, ServerMessage, TrackId};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Cine primește `LocalStatus` (în aplicație: un eveniment Tauri către UI).
pub type StatusSink = Box<dyn Fn(LocalStatus) + Send>;

/// O piesă încărcată pentru Waiting, al cărei `Prepared` îl așteptăm ca să
/// răspundem `Ready`.
#[derive(Debug, Clone)]
pub struct PendingReady {
    /// ID-ul piesei LOCALE (poate diferi de al camerei, la potrivirea după titlu).
    pub local_id: TrackId,
    pub queue_item_id: String,
}

/// Ce trimitem UI-ului despre redarea locală în cameră (în aplicație:
/// evenimentul `room://local`, rar: doar când se schimbă ceva).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct LocalStatus {
    /// Elementele din coadă pe care nu le am în bibliotecă.
    pub missing: Vec<String>,
    /// Pentru elementele găsite: ID-ul piesei locale (ca UI-ul să arate
    /// titlul și coperta din biblioteca mea).
    pub local_ids: HashMap<String, String>,
}

pub struct RoomPlayer {
    audio: AudioHandle,
    db_path: PathBuf,
    library: Option<Library>,
    net: Arc<Mutex<Option<NetClient>>>,
    on_status: StatusSink,
    /// Împărțit cu firul care primește evenimentele audio (vezi `on_prepared`).
    pub pending_ready: Arc<Mutex<Option<PendingReady>>>,
    queue: Vec<QueueItem>,
    playback: Option<RoomPlayback>,
    /// Rezultatul căutării în bibliotecă, pe element de coadă.
    matches: HashMap<String, Option<LibraryTrack>>,
    /// `true` cât timp camera controlează motorul audio.
    active: bool,
    last_status: Option<LocalStatus>,
    /// Ancora primită înainte ca ceasul să fie măsurat (ex. imediat după
    /// reconectare): o aplicăm la primul offset de ceas.
    deferred: bool,
    /// Offset-ul de ceas folosit la ultima programare (ms).
    applied_offset: Option<f64>,
}

/// Dacă estimarea ceasului se mută cu mai mult de atât, reprogramăm ancora.
/// (Ieftin: motorul audio doar își mută linia de timp, fără seek; așa
/// urmărim și deriva lentă a ceasului de sistem față de server.)
const REAPPLY_OFFSET_CHANGE_MS: f64 = 2.0;

impl RoomPlayer {
    pub fn new(
        audio: AudioHandle,
        db_path: PathBuf,
        net: Arc<Mutex<Option<NetClient>>>,
        on_status: StatusSink,
        pending_ready: Arc<Mutex<Option<PendingReady>>>,
    ) -> Self {
        Self {
            audio,
            db_path,
            library: None,
            net,
            on_status,
            pending_ready,
            queue: Vec::new(),
            playback: None,
            matches: HashMap::new(),
            active: false,
            last_status: None,
            deferred: false,
            applied_offset: None,
        }
    }

    /// Starea conexiunii s-a schimbat (inclusiv un offset de ceas nou).
    ///
    /// - Dacă așteptam ceasul ca să aplicăm o ancoră, acum o aplicăm.
    /// - Dacă estimarea ceasului s-a mutat vizibil (ex. după reconectare, pe
    ///   alt drum prin rețea), reprogramăm ancora curentă cu noul offset;
    ///   motorul audio corectează lin, fără reîncărcare.
    pub fn on_status(&mut self, status: &ConnectionStatus) {
        let Some(offset) = status.offset_ms else {
            return;
        };
        let moved = self
            .applied_offset
            .is_some_and(|o| (o - offset).abs() > REAPPLY_OFFSET_CHANGE_MS);
        if self.deferred || (moved && self.playback.as_ref().is_some_and(|p| !p.waiting)) {
            self.apply(self.playback.clone());
        }
    }

    /// Reacționează la un mesaj al serverului.
    pub fn on_server(&mut self, msg: &ServerMessage) {
        match msg {
            ServerMessage::RoomJoined {
                queue, playback, ..
            } => {
                self.set_queue(queue.clone());
                self.apply(playback.clone());
            }
            ServerMessage::QueueUpdate { queue, .. } => {
                self.set_queue(queue.clone());
                self.preload_next();
            }
            ServerMessage::PlaybackUpdate { playback, .. } => self.apply(playback.clone()),
            ServerMessage::RoomLeft => self.leave(),
            _ => {}
        }
    }

    /// Am ieșit din cameră (sau am pierdut-o): oprim redarea comună.
    pub fn leave(&mut self) {
        if self.active {
            self.audio.send(Command::Stop);
        }
        self.active = false;
        self.queue.clear();
        self.playback = None;
        self.matches.clear();
        *self.pending_ready.lock().unwrap() = None;
        self.emit_status();
    }

    fn set_queue(&mut self, queue: Vec<QueueItem>) {
        // Uităm potrivirile pentru elementele care nu mai sunt în coadă și
        // le căutăm pe cele noi (ca UI-ul să arate imediat ce lipsește).
        self.matches
            .retain(|id, _| queue.iter().any(|q| &q.id == id));
        self.queue = queue;
        let items: Vec<QueueItem> = self.queue.clone();
        for item in &items {
            self.resolve(item);
        }
        self.emit_status();
    }

    /// Caută elementul în biblioteca locală (o singură dată per element).
    fn resolve(&mut self, item: &QueueItem) -> Option<LibraryTrack> {
        if let Some(found) = self.matches.get(&item.id) {
            return found.clone();
        }
        if self.library.is_none() {
            self.library = Library::open(&self.db_path)
                .inspect_err(|e| tracing::error!("nu pot deschide biblioteca: {e}"))
                .ok();
        }
        let found = self.library.as_ref().and_then(|lib| {
            lib.find_match(
                &item.track.track_id,
                &item.track.title,
                item.track.artist.as_deref(),
                item.track.duration_ms,
            )
            .inspect_err(|e| tracing::warn!("căutare eșuată: {e}"))
            .ok()
            .flatten()
        });
        if found.is_none() {
            tracing::info!(title = %item.track.title, "piesa lipsește din biblioteca locală");
        }
        self.matches.insert(item.id.clone(), found.clone());
        found
    }

    /// Aplică ancora primită de la server pe motorul audio local.
    fn apply(&mut self, playback: Option<RoomPlayback>) {
        self.playback = playback.clone();
        self.deferred = false;
        let Some(p) = playback else {
            if self.active {
                self.audio.send(Command::Stop);
            }
            *self.pending_ready.lock().unwrap() = None;
            return;
        };
        self.active = true;
        let Some(item) = self.queue.iter().find(|q| q.id == p.queue_item_id).cloned() else {
            tracing::warn!("ancora indică un element care nu e în coadă");
            return;
        };
        let local = self.resolve(&item);

        if p.waiting {
            match local {
                Some(t) => {
                    // Încărcăm în pauză; răspundem `Ready` la `Prepared`.
                    *self.pending_ready.lock().unwrap() = Some(PendingReady {
                        local_id: t.track.id,
                        queue_item_id: item.id.clone(),
                    });
                    self.audio.send(Command::Prepare(AudioItem {
                        id: t.track.id,
                        path: t.path,
                    }));
                }
                None => {
                    // Lipsește: stăm pe mut până la piesa următoare.
                    self.audio.send(Command::Stop);
                    self.request(RoomRequest::Ready {
                        queue_item_id: item.id.clone(),
                        found: false,
                    });
                }
            }
            return;
        }

        let Some(t) = local else {
            self.audio.send(Command::Stop);
            return;
        };
        // Ora de server -> momentul local. Dacă ceasul încă nu e măsurat
        // (ex. imediat după reconectare, snapshot-ul camerei a sosit înaintea
        // primului Pong), NU pornim „acum" la întâmplare: amânăm până la
        // primul offset (vezi `on_status`). Playerul își continuă între timp
        // linia de timp veche, care de obicei e încă bună.
        let (at, offset) = {
            let net = self.net.lock().unwrap();
            let Some(n) = net.as_ref() else { return };
            (n.local_instant_for(p.at_server_ms), n.status().offset_ms)
        };
        let Some(at) = at else {
            self.deferred = true;
            return;
        };
        self.deferred = false;
        self.applied_offset = offset;
        self.audio.send(Command::Schedule(Scheduled {
            item: AudioItem {
                id: t.track.id,
                path: t.path,
            },
            position_ms: p.position_ms,
            at,
            paused: p.paused,
        }));
        self.preload_next();
    }

    /// Deschide dinainte piesa următoare din coadă (dacă o am).
    fn preload_next(&mut self) {
        let Some(p) = &self.playback else { return };
        let Some(i) = self.queue.iter().position(|q| q.id == p.queue_item_id) else {
            return;
        };
        if let Some(next) = self.queue.get(i + 1).cloned()
            && let Some(t) = self.resolve(&next)
        {
            self.audio.send(Command::Preload(t.path));
        }
    }

    fn request(&self, r: RoomRequest) {
        if let Some(n) = self.net.lock().unwrap().as_ref() {
            n.room_request(r);
        }
    }

    /// Anunță UI-ul ce lipsește și ce piesă locală corespunde fiecărui element.
    fn emit_status(&mut self) {
        let status = LocalStatus {
            missing: self
                .queue
                .iter()
                .filter(|q| matches!(self.matches.get(&q.id), Some(None)))
                .map(|q| q.id.clone())
                .collect(),
            local_ids: self
                .matches
                .iter()
                .filter_map(|(id, t)| t.as_ref().map(|t| (id.clone(), t.track.id.to_hex())))
                .collect(),
        };
        if self.last_status.as_ref() != Some(&status) {
            (self.on_status)(status.clone());
            self.last_status = Some(status);
        }
    }
}

/// Apelat de firul evenimentelor audio când o piesă e gata: dacă era cea
/// așteptată pentru Waiting, răspundem serverului `Ready`.
pub fn on_prepared(
    track_id: &TrackId,
    pending: &Mutex<Option<PendingReady>>,
    net: &Mutex<Option<NetClient>>,
) {
    let mut p = pending.lock().unwrap();
    if p.as_ref().is_some_and(|p| &p.local_id == track_id) {
        let ready = p.take().unwrap();
        if let Some(n) = net.lock().unwrap().as_ref() {
            n.room_request(RoomRequest::Ready {
                queue_item_id: ready.queue_item_id,
                found: true,
            });
        }
    }
}
