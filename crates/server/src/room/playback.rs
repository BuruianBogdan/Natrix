//! Redarea comună a camerei: coada, ancora de timp și starea Waiting.
//!
//! Serverul e SINGURA autoritate. Clienții trimit cereri (RequestPlay,
//! RequestPause, AddToQueue…), fiecare cu `version`-ul stării pe care o văd.
//! Actorul camerei le ia pe rând:
//!
//! 1. verifică versiunea (o cerere bazată pe o stare veche e respinsă cu
//!    `StaleVersion`: așa două click-uri simultane nu se calcă);
//! 2. verifică permisiunea („Doar host-ul controlează redarea");
//! 3. schimbă starea, crește `version` și trimite TUTUROR noua stare.
//!
//! Comenzile de redare se programează puțin în viitor (`schedule_lead`,
//! implicit 300 ms): ancora spune „de la ora de server ACUM + 300 ms", ca
//! mesajul să ajungă la toți înainte de momentul în care trebuie executat.
//!
//! Înainte de fiecare piesă nouă camera intră în starea Waiting: așteaptă ca
//! membrii conectați să răspundă `Ready` (piesa e găsită și încărcată) sau
//! că le lipsește. Când au răspuns toți, sau după `ready_timeout` (5 s),
//! piesa pornește pentru toată lumea; cine n-a fost gata ajunge din urmă
//! singur, din ancoră.

use super::Room;
use crate::code::generate_item_id;
use natrix_protocol::{ClientMessage, DeviceId, ErrorCode, QueueItem, RoomPlayback, ServerMessage};
use natrix_sync::current_position;
use std::collections::HashSet;
use std::time::Duration;

/// Starea Waiting a piesei curente.
pub(super) struct Waiting {
    queue_item_id: String,
    /// Membrii conectați la începutul așteptării: de la ei așteptăm răspuns.
    expected: HashSet<DeviceId>,
    ready: Vec<DeviceId>,
    missing: Vec<DeviceId>,
}

/// Ce fel de cerere e (pentru permisiuni).
enum Kind {
    /// Controlează redarea sau ordinea cozii: doar host-ul, dacă e activat `host_only`.
    Control,
    /// Adăugare în coadă: oricine.
    Add,
    /// Doar host-ul, mereu.
    HostSetting,
}

impl Room {
    /// Ora curentă pe ceasul serverului (ms).
    fn now_ms(&self) -> u64 {
        self.timings.clock.elapsed().as_millis() as u64
    }

    /// Momentul la care se execută o comandă trimisă acum.
    fn scheduled_ms(&self) -> u64 {
        self.now_ms() + self.timings.schedule_lead.as_millis() as u64
    }

    fn is_host(&self, device_id: &str) -> bool {
        self.members
            .first()
            .is_some_and(|m| m.device_id == device_id)
    }

    fn reply_error(&self, device_id: &str, code: ErrorCode, message: impl Into<String>) {
        if let Some(tx) = self
            .members
            .iter()
            .find(|m| m.device_id == device_id)
            .and_then(|m| m.conn.as_ref().map(|(_, tx)| tx))
        {
            let _ = tx.send(ServerMessage::error(code, message));
        }
    }

    /// Punctul de intrare pentru toate cererile de redare / coadă.
    pub(super) fn request(&mut self, device_id: &str, _conn: super::ConnId, msg: ClientMessage) {
        // `Ready` nu e o cerere de schimbare, ci un răspuns: fără versiune.
        if let ClientMessage::Ready {
            queue_item_id,
            found,
        } = msg
        {
            self.ready(device_id, &queue_item_id, found);
            return;
        }

        let (version, kind) = match &msg {
            ClientMessage::RequestPlay { version, .. }
            | ClientMessage::RequestPause { version }
            | ClientMessage::RequestResume { version }
            | ClientMessage::RequestSeek { version, .. }
            | ClientMessage::RequestSkip { version }
            | ClientMessage::RemoveFromQueue { version, .. }
            | ClientMessage::MoveInQueue { version, .. } => (*version, Kind::Control),
            ClientMessage::AddToQueue {
                version, play_now, ..
            } => (*version, if *play_now { Kind::Control } else { Kind::Add }),
            ClientMessage::SetHostOnly { version, .. } => (*version, Kind::HostSetting),
            _ => return, // celelalte mesaje nu ajung aici
        };

        if version != self.version {
            return self.reply_error(
                device_id,
                ErrorCode::StaleVersion,
                format!(
                    "starea camerei s-a schimbat între timp (versiunea {} față de {version}); încearcă din nou",
                    self.version
                ),
            );
        }
        let allowed = match kind {
            Kind::Add => true,
            Kind::Control => !self.host_only || self.is_host(device_id),
            Kind::HostSetting => self.is_host(device_id),
        };
        if !allowed {
            return self.reply_error(
                device_id,
                ErrorCode::NotAllowed,
                "doar host-ul controlează redarea în această cameră",
            );
        }

        let result = match msg {
            ClientMessage::RequestPlay { queue_item_id, .. } => self.play(queue_item_id),
            ClientMessage::RequestPause { .. } => self.pause(),
            ClientMessage::RequestResume { .. } => self.resume(),
            ClientMessage::RequestSeek { position_ms, .. } => self.seek(position_ms),
            ClientMessage::RequestSkip { .. } => self.skip(),
            ClientMessage::AddToQueue {
                track, play_now, ..
            } => {
                let item = QueueItem {
                    id: generate_item_id(),
                    track,
                    added_by: device_id.to_string(),
                };
                let id = item.id.clone();
                self.queue.push(item);
                self.queue_changed();
                if play_now {
                    self.play(Some(id))
                } else {
                    Ok(())
                }
            }
            ClientMessage::RemoveFromQueue { queue_item_id, .. } => {
                self.remove_item(&queue_item_id)
            }
            ClientMessage::MoveInQueue {
                queue_item_id,
                to_index,
                ..
            } => self.move_item(&queue_item_id, to_index),
            ClientMessage::SetHostOnly { host_only, .. } => {
                self.host_only = host_only;
                self.version += 1;
                self.broadcast(
                    ServerMessage::HostOnlyChanged {
                        host_only,
                        version: self.version,
                    },
                    None,
                );
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(message) = result {
            self.reply_error(device_id, ErrorCode::InvalidRequest, message);
        }
    }

    // ------------------------------------------------------------ redare

    fn current_index(&self) -> Option<usize> {
        let id = &self.playback.as_ref()?.queue_item_id;
        self.queue.iter().position(|q| &q.id == id)
    }

    fn duration_of(&self, queue_item_id: &str) -> Option<u64> {
        self.queue
            .iter()
            .find(|q| q.id == queue_item_id)
            .map(|q| q.track.duration_ms)
    }

    fn play(&mut self, queue_item_id: Option<String>) -> Result<(), String> {
        match queue_item_id {
            Some(id) => {
                let i = self
                    .queue
                    .iter()
                    .position(|q| q.id == id)
                    .ok_or("piesa nu mai e în coadă")?;
                self.start_item(i);
                Ok(())
            }
            None => match &self.playback {
                Some(p) if p.paused && !p.waiting => self.resume(),
                Some(_) => Ok(()), // se redă deja
                None if !self.queue.is_empty() => {
                    self.start_item(0);
                    Ok(())
                }
                None => Err("coada e goală".into()),
            },
        }
    }

    /// Pornește elementul `i` din coadă: întâi starea Waiting.
    fn start_item(&mut self, i: usize) {
        let item = self.queue[i].clone();
        let expected: HashSet<DeviceId> = self
            .members
            .iter()
            .filter(|m| m.conn.is_some())
            .map(|m| m.device_id.clone())
            .collect();
        self.waiting = Some(Waiting {
            queue_item_id: item.id.clone(),
            expected,
            ready: Vec::new(),
            missing: Vec::new(),
        });
        self.set_playback(Some(RoomPlayback {
            track_id: item.track.track_id,
            queue_item_id: item.id,
            position_ms: 0,
            at_server_ms: self.now_ms(),
            paused: true,
            waiting: true,
            version: 0, // completat în `set_playback`
        }));
        self.broadcast_ready_status();
        let version = self.version;
        self.schedule(
            self.timings.ready_timeout,
            super::RoomCmd::ReadyTimeout { version },
        );
    }

    /// Un membru a răspuns la Waiting.
    fn ready(&mut self, device_id: &str, queue_item_id: &str, found: bool) {
        let Some(w) = self.waiting.as_mut() else {
            return;
        };
        if w.queue_item_id != queue_item_id
            || w.ready.iter().chain(&w.missing).any(|d| d == device_id)
        {
            return;
        }
        if found {
            w.ready.push(device_id.to_string());
        } else {
            w.missing.push(device_id.to_string());
        }
        self.broadcast_ready_status();
        self.check_all_ready();
    }

    /// Un membru a plecat sau s-a deconectat: nu-l mai așteptăm.
    pub(super) fn member_gone(&mut self, device_id: &str) {
        if let Some(w) = self.waiting.as_mut()
            && w.expected.remove(device_id)
        {
            self.check_all_ready();
        }
    }

    fn check_all_ready(&mut self) {
        let done = self.waiting.as_ref().is_some_and(|w| {
            w.expected
                .iter()
                .all(|d| w.ready.contains(d) || w.missing.contains(d))
        });
        if done {
            self.begin_playing();
        }
    }

    pub(super) fn ready_timeout(&mut self, version: u64) {
        if version == self.version && self.waiting.is_some() {
            tracing::debug!(code = %self.code, "timeout la Ready: pornim fără cei care n-au răspuns");
            self.begin_playing();
        }
    }

    /// Gata de pornire: ancora devine „de la 0, la ora ACUM + lead".
    fn begin_playing(&mut self) {
        let Some(w) = self.waiting.take() else { return };
        let Some(mut p) = self.playback.clone() else {
            return;
        };
        tracing::debug!(
            code = %self.code,
            ready = w.ready.len(),
            missing = w.missing.len(),
            "pornesc piesa"
        );
        p.position_ms = 0;
        p.at_server_ms = self.scheduled_ms();
        p.paused = false;
        p.waiting = false;
        self.set_playback(Some(p));
        self.schedule_track_end();
    }

    fn pause(&mut self) -> Result<(), String> {
        let p = self.playback.clone().ok_or("nu se redă nimic")?;
        if p.paused || p.waiting {
            return Ok(());
        }
        let at = self.scheduled_ms();
        self.set_playback(Some(RoomPlayback {
            position_ms: current_position(&p, at),
            at_server_ms: at,
            paused: true,
            ..p
        }));
        Ok(())
    }

    fn resume(&mut self) -> Result<(), String> {
        let p = self.playback.clone().ok_or("nu se redă nimic")?;
        if !p.paused || p.waiting {
            return Ok(());
        }
        self.set_playback(Some(RoomPlayback {
            at_server_ms: self.scheduled_ms(),
            paused: false,
            ..p
        }));
        self.schedule_track_end();
        Ok(())
    }

    fn seek(&mut self, position_ms: u64) -> Result<(), String> {
        let p = self.playback.clone().ok_or("nu se redă nimic")?;
        if p.waiting {
            return Err("piesa încă se încarcă".into());
        }
        let duration = self.duration_of(&p.queue_item_id).unwrap_or(u64::MAX);
        let paused = p.paused;
        self.set_playback(Some(RoomPlayback {
            position_ms: position_ms.min(duration),
            at_server_ms: self.scheduled_ms(),
            ..p
        }));
        if !paused {
            self.schedule_track_end();
        }
        Ok(())
    }

    fn skip(&mut self) -> Result<(), String> {
        let i = self.current_index().ok_or("nu se redă nimic")?;
        self.advance_from(i + 1);
        Ok(())
    }

    /// Pornește elementul `i` dacă există, altfel oprește redarea.
    fn advance_from(&mut self, i: usize) {
        if i < self.queue.len() {
            self.start_item(i);
        } else {
            self.waiting = None;
            self.set_playback(None);
        }
    }

    /// Programează verificarea sfârșitului piesei curente.
    fn schedule_track_end(&mut self) {
        let Some(p) = &self.playback else { return };
        let Some(duration) = self.duration_of(&p.queue_item_id) else {
            return;
        };
        let end_ms = p.at_server_ms + duration.saturating_sub(p.position_ms);
        let delay = Duration::from_millis(end_ms.saturating_sub(self.now_ms()));
        let version = self.version;
        self.schedule(delay, super::RoomCmd::TrackEnd { version });
    }

    /// Timer: piesa s-a terminat (dacă între timp nu s-a schimbat nimic).
    pub(super) fn track_end(&mut self, version: u64) {
        if version != self.version {
            return;
        }
        if let Some(i) = self.current_index() {
            self.advance_from(i + 1);
        }
    }

    /// Înlocuiește ancora, crește versiunea și anunță pe toată lumea.
    fn set_playback(&mut self, playback: Option<RoomPlayback>) {
        self.version += 1;
        self.playback = playback.map(|p| RoomPlayback {
            version: self.version,
            ..p
        });
        self.broadcast(
            ServerMessage::PlaybackUpdate {
                playback: self.playback.clone(),
                version: self.version,
            },
            None,
        );
    }

    fn broadcast_ready_status(&self) {
        if let Some(w) = &self.waiting {
            self.broadcast(
                ServerMessage::ReadyStatus {
                    queue_item_id: w.queue_item_id.clone(),
                    ready: w.ready.clone(),
                    missing: w.missing.clone(),
                },
                None,
            );
        }
    }

    // ------------------------------------------------------------- coadă

    fn queue_changed(&mut self) {
        self.version += 1;
        self.broadcast(
            ServerMessage::QueueUpdate {
                queue: self.queue.clone(),
                version: self.version,
            },
            None,
        );
    }

    fn remove_item(&mut self, queue_item_id: &str) -> Result<(), String> {
        let i = self
            .queue
            .iter()
            .position(|q| q.id == queue_item_id)
            .ok_or("piesa nu mai e în coadă")?;
        let was_current = self.current_index() == Some(i);
        self.queue.remove(i);
        self.queue_changed();
        if was_current {
            // Piesa care se reda a fost scoasă: trecem la următoarea
            // (care acum are indexul `i`).
            self.advance_from(i);
        }
        Ok(())
    }

    fn move_item(&mut self, queue_item_id: &str, to_index: usize) -> Result<(), String> {
        let from = self
            .queue
            .iter()
            .position(|q| q.id == queue_item_id)
            .ok_or("piesa nu mai e în coadă")?;
        let item = self.queue.remove(from);
        let to = to_index.min(self.queue.len());
        self.queue.insert(to, item);
        self.queue_changed();
        Ok(())
    }
}
