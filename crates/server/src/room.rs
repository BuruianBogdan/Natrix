//! O cameră = un ACTOR: un task tokio propriu, cu o „cutie poștală" (canal
//! mpsc) din care își ia evenimentele și le procesează pe rând.
//!
//! # De ce actor și nu `Mutex<Room>`?
//!
//! Varianta cu mutex ar arăta așa: fiecare conexiune ia lacătul camerei,
//! modifică lista de membri, trimite mesaje celorlalți, eliberează lacătul.
//! Problemele apar repede:
//!
//! - **Ordinea.** Două conexiuni care fac „join" și „leave" simultan pot
//!   ajunge să trimită notificările în ordine diferită față de cum s-au
//!   schimbat datele. Cu un actor, totul se întâmplă într-o singură ordine,
//!   aceeași pentru toată lumea.
//! - **Lacăt ținut peste `.await`.** Dacă în timp ce ții mutex-ul aștepți
//!   ceva (rețea, un timer), blochezi toată camera; cu `std::sync::Mutex` e
//!   chiar eroare de compilare/deadlock. Actorul nu are lacăte deloc.
//! - **Timere.** „Scoate-l pe X peste 60 s dacă nu revine" devine un simplu
//!   mesaj `GraceExpired` pe care actorul și-l trimite singur mai târziu.
//!   Cu mutex-uri ar trebui sincronizat și timer-ul cu restul.
//! - **Fără deadlock-uri.** Un singur task deține starea, deci nu există
//!   două lacăte luate în ordine greșită.
//!
//! Prețul: comunicarea e asincronă (trimiți un mesaj, nu apelezi o funcție).
//! Câștigăm însă exact ce ne trebuie la redare: comenzile Play/Pauză/Seek
//! sunt serializate natural și fiecare primește un `version` crescător
//! (vezi `playback.rs`).

mod playback;
mod voice;

use crate::registry::Registry;
use natrix_protocol::{ClientMessage, DeviceId, Member, QueueItem, RoomPlayback, ServerMessage};
use playback::Waiting;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

/// Canalul prin care camera trimite mesaje unei conexiuni. Nelimitat,
/// ca actorul să nu aștepte niciodată după un client lent.
pub type ClientTx = mpsc::UnboundedSender<ServerMessage>;

/// ID unic al unei conexiuni WebSocket. Un dispozitiv care se reconectează
/// are altă conexiune; așa deosebim „s-a închis conexiunea VECHE" de
/// „s-a închis conexiunea curentă".
pub type ConnId = u64;

static NEXT_CONN_ID: AtomicU64 = AtomicU64::new(1);

pub fn next_conn_id() -> ConnId {
    NEXT_CONN_ID.fetch_add(1, Ordering::Relaxed)
}

/// Evenimentele pe care le primește actorul.
pub enum RoomCmd {
    /// Un dispozitiv intră (sau revine) în cameră.
    /// `joined` primește `()` după ce a fost adăugat; dacă e aruncat fără
    /// răspuns, camera tocmai s-a închis.
    Join {
        device_id: DeviceId,
        name: String,
        conn: ConnId,
        tx: ClientTx,
        joined: oneshot::Sender<()>,
    },
    /// Ieșire voluntară.
    Leave { device_id: DeviceId, conn: ConnId },
    /// Conexiunea s-a închis (poate reveni în perioada de grație).
    Disconnected { device_id: DeviceId, conn: ConnId },
    /// Timer intern: a expirat perioada de grație a unui membru.
    GraceExpired { device_id: DeviceId, epoch: u64 },
    /// Timer intern: camera e goală de prea mult timp.
    EmptyExpired { epoch: u64 },
    /// O cerere de redare sau de coadă de la un membru (RequestPlay,
    /// AddToQueue, Ready…), trimisă mai departe de conexiune.
    Request {
        device_id: DeviceId,
        conn: ConnId,
        msg: ClientMessage,
    },
    /// Timer intern: a expirat așteptarea „Ready" pentru starea `version`.
    ReadyTimeout { version: u64 },
    /// Timer intern: piesa pornită în starea `version` ar trebui să se fi terminat.
    TrackEnd { version: u64 },
}

/// „Adresa" unei camere: capătul de trimitere al cutiei poștale.
#[derive(Clone)]
pub struct RoomHandle {
    pub code: String,
    tx: mpsc::Sender<RoomCmd>,
}

impl RoomHandle {
    /// Trimite un eveniment. `false` = camera s-a închis între timp.
    pub async fn send(&self, cmd: RoomCmd) -> bool {
        self.tx.send(cmd).await.is_ok()
    }
}

/// Setările de timp ale unei camere.
#[derive(Clone, Copy)]
pub struct RoomTimings {
    pub reconnect_grace: Duration,
    pub empty_ttl: Duration,
    /// Cu cât în viitor programăm comenzile de redare.
    pub schedule_lead: Duration,
    /// Cât așteptăm „Ready" de la membri înainte de o piesă nouă.
    pub ready_timeout: Duration,
    /// Originea ceasului serverului (același ca în `Pong`).
    pub clock: Instant,
}

/// Un membru, așa cum îl ține actorul.
struct MemberState {
    device_id: DeviceId,
    name: String,
    /// Conexiunea activă; `None` = deconectat, în perioada de grație.
    conn: Option<(ConnId, ClientTx)>,
    /// Crește la fiecare deconectare; un `GraceExpired` vechi (de la o
    /// deconectare anterioară) are alt epoch și e ignorat.
    epoch: u64,
    /// `Some` cât timp membrul e în vocea camerei.
    voice: Option<voice::InVoice>,
}

impl MemberState {
    fn public(&self) -> Member {
        Member {
            device_id: self.device_id.clone(),
            name: self.name.clone(),
            connected: self.conn.is_some(),
        }
    }
}

/// Starea camerei. Trăiește DOAR în task-ul actorului.
struct Room {
    code: String,
    db_id: i64,
    /// Membrii în ordinea intrării. Host-ul e mereu primul: când pleacă,
    /// rolul trece automat la următorul.
    members: Vec<MemberState>,
    timings: RoomTimings,
    /// Crește ori de câte ori camera devine goală (sau nu mai e goală).
    empty_epoch: u64,
    /// Ancora de redare: ce piesă, din ce poziție, de la ce moment (ceasul
    /// serverului). `None` = nu se redă nimic.
    playback: Option<RoomPlayback>,
    /// Coada comună.
    queue: Vec<QueueItem>,
    /// Versiunea stării (coadă + redare + setări). Crește la orice schimbare;
    /// cererile bazate pe o versiune veche sunt respinse.
    version: u64,
    /// „Doar host-ul controlează redarea".
    host_only: bool,
    /// Starea Waiting: cine a încărcat piesa curentă.
    waiting: Option<Waiting>,
    /// Următorul `speaker_id` de dat (fiecare intrare în voce primește altul).
    next_speaker: u16,
    /// Ca să-și programeze singur evenimente (timere).
    self_tx: mpsc::Sender<RoomCmd>,
    registry: Arc<Registry>,
}

/// Pornește actorul unei camere noi și întoarce adresa lui.
pub fn spawn_room(
    code: String,
    db_id: i64,
    timings: RoomTimings,
    registry: Arc<Registry>,
) -> RoomHandle {
    let (tx, rx) = mpsc::channel(256);
    let room = Room {
        code: code.clone(),
        db_id,
        members: Vec::new(),
        timings,
        empty_epoch: 0,
        playback: None,
        queue: Vec::new(),
        version: 0,
        host_only: false,
        waiting: None,
        next_speaker: 1,
        self_tx: tx.clone(),
        registry,
    };
    tokio::spawn(room.run(rx));
    RoomHandle { code, tx }
}

impl Room {
    async fn run(mut self, mut inbox: mpsc::Receiver<RoomCmd>) {
        tracing::info!(code = %self.code, "cameră deschisă");
        // Camera nou-creată e goală până intră creatorul; dacă n-ar intra
        // niciodată, timer-ul o închide.
        self.schedule_empty_check();

        while let Some(cmd) = inbox.recv().await {
            let keep_running = self.handle(cmd);
            if !keep_running {
                break;
            }
        }

        // Închiderea: camera dispare din registru, iar mesajele rămase în
        // cutie sunt aruncate (cei care așteptau `joined` primesc eroare).
        self.registry.remove(&self.code, self.db_id).await;
        tracing::info!(code = %self.code, "cameră închisă");
    }

    /// Procesează un eveniment. Întoarce `false` când camera trebuie închisă.
    fn handle(&mut self, cmd: RoomCmd) -> bool {
        match cmd {
            RoomCmd::Join {
                device_id,
                name,
                conn,
                tx,
                joined,
            } => self.join(device_id, name, conn, tx, joined),
            RoomCmd::Leave { device_id, conn } => {
                if let Some(i) = self.index_of(&device_id) {
                    // Ieșirea vine doar de la conexiunea curentă a membrului.
                    if self.members[i]
                        .conn
                        .as_ref()
                        .is_some_and(|(c, _)| *c == conn)
                    {
                        if let Some((_, tx)) = &self.members[i].conn {
                            let _ = tx.send(ServerMessage::RoomLeft);
                        }
                        self.remove(i);
                    }
                }
            }
            RoomCmd::Disconnected { device_id, conn } => {
                if let Some(i) = self.index_of(&device_id) {
                    let m = &mut self.members[i];
                    if m.conn.as_ref().is_some_and(|(c, _)| *c == conn) {
                        m.conn = None;
                        m.epoch += 1;
                        let (member, epoch) = (m.public(), m.epoch);
                        tracing::debug!(code = %self.code, %device_id, "membru deconectat, aștept revenirea");
                        self.broadcast(ServerMessage::MemberUpdated { member }, None);
                        // Cine s-a deconectat nu mai e așteptat să încarce piesa.
                        self.member_gone(&device_id);
                        // Vocea nu așteaptă: la revenire cere un token nou.
                        self.voice_leave(i);
                        self.schedule(
                            self.timings.reconnect_grace,
                            RoomCmd::GraceExpired { device_id, epoch },
                        );
                    }
                }
            }
            RoomCmd::GraceExpired { device_id, epoch } => {
                if let Some(i) = self.index_of(&device_id) {
                    let m = &self.members[i];
                    if m.conn.is_none() && m.epoch == epoch {
                        tracing::debug!(code = %self.code, %device_id, "n-a revenit la timp, îl scot");
                        self.remove(i);
                    }
                }
            }
            RoomCmd::EmptyExpired { epoch } => {
                if self.members.is_empty() && epoch == self.empty_epoch {
                    return false;
                }
            }
            RoomCmd::Request {
                device_id,
                conn,
                msg,
            } => {
                if !self.voice_request(&device_id, conn, &msg) {
                    self.request(&device_id, conn, msg);
                }
            }
            RoomCmd::ReadyTimeout { version } => self.ready_timeout(version),
            RoomCmd::TrackEnd { version } => self.track_end(version),
        }
        true
    }

    fn join(
        &mut self,
        device_id: DeviceId,
        name: String,
        conn: ConnId,
        tx: ClientTx,
        joined: oneshot::Sender<()>,
    ) {
        let was_empty = self.members.is_empty();
        match self.index_of(&device_id) {
            // Revine un membru existent (reconectare în perioada de grație,
            // sau același dispozitiv deschis din nou).
            Some(i) => {
                let m = &mut self.members[i];
                if let Some((_, old_tx)) = m.conn.replace((conn, tx)) {
                    // Conexiunea veche e înlocuită: îi spunem că a ieșit.
                    let _ = old_tx.send(ServerMessage::RoomLeft);
                }
                self.voice_leave(i);
                let m = &mut self.members[i];
                m.name = name;
                m.epoch += 1; // anulează un eventual GraceExpired în așteptare
                let member = m.public();
                self.broadcast(ServerMessage::MemberUpdated { member }, Some(i));
                self.send_snapshot(i);
            }
            None => {
                let member = MemberState {
                    device_id,
                    name,
                    conn: Some((conn, tx)),
                    epoch: 0,
                    voice: None,
                };
                let public = member.public();
                self.members.push(member);
                let i = self.members.len() - 1;
                self.broadcast(ServerMessage::MemberJoined { member: public }, Some(i));
                self.send_snapshot(i);
            }
        }
        if was_empty {
            // Camera nu mai e goală: anulăm timer-ul de ștergere.
            self.empty_epoch += 1;
        }
        let _ = joined.send(());
    }

    /// Scoate membrul `i` și anunță ceilalți membri.
    fn remove(&mut self, i: usize) {
        self.voice_leave(i);
        let removed = self.members.remove(i);
        self.member_gone(&removed.device_id);
        tracing::debug!(code = %self.code, device_id = %removed.device_id, "membru scos");
        self.broadcast(
            ServerMessage::MemberLeft {
                device_id: removed.device_id,
            },
            None,
        );
        if i == 0
            && let Some(new_host) = self.members.first()
        {
            let host_id = new_host.device_id.clone();
            tracing::debug!(code = %self.code, %host_id, "host nou");
            self.broadcast(ServerMessage::HostChanged { host_id }, None);
        }
        if self.members.is_empty() {
            self.empty_epoch += 1;
            self.schedule_empty_check();
        }
    }

    /// Trimite membrului `i` starea completă a camerei.
    fn send_snapshot(&self, i: usize) {
        if let Some((_, tx)) = &self.members[i].conn {
            let _ = tx.send(ServerMessage::RoomJoined {
                code: self.code.clone(),
                members: self.members.iter().map(MemberState::public).collect(),
                host_id: self.members[0].device_id.clone(),
                queue: self.queue.clone(),
                playback: self.playback.clone(),
                host_only: self.host_only,
                version: self.version,
                voice: self.voice_members(),
            });
        }
    }

    /// Trimite un mesaj tuturor membrilor conectați, eventual fără `except`.
    fn broadcast(&self, msg: ServerMessage, except: Option<usize>) {
        for (i, m) in self.members.iter().enumerate() {
            if Some(i) == except {
                continue;
            }
            if let Some((_, tx)) = &m.conn {
                let _ = tx.send(msg.clone());
            }
        }
    }

    fn index_of(&self, device_id: &str) -> Option<usize> {
        self.members.iter().position(|m| m.device_id == device_id)
    }

    fn schedule_empty_check(&self) {
        let epoch = self.empty_epoch;
        self.schedule(self.timings.empty_ttl, RoomCmd::EmptyExpired { epoch });
    }

    /// Își trimite singur `cmd` peste `delay` (un timer = un task mic).
    fn schedule(&self, delay: Duration, cmd: RoomCmd) {
        let tx = self.self_tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            let _ = tx.send(cmd).await;
        });
    }
}
