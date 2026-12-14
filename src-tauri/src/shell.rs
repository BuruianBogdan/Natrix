//! Ce se vede din Natrix în afara ferestrei principale: tray-ul și overlay-ul.
//!
//! Oricine schimbă ceva (redare, cameră, voce, setări) doar „înghiontește"
//! firul `natrix-shell` cu [`poke`]. El adună schimbările apropiate, citește
//! starea o singură dată și actualizează doar ce diferă. Așa nimeni nu ține
//! vreun lock cât vorbim cu sistemul de ferestre.

use crate::AppState;
use crate::{overlay, tray};
use natrix_audio::PlayerState;
use natrix_core::TrackId;
use natrix_desktop::view::{Snapshot, Track};
use natrix_voice::VoiceState;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;
use tauri::{AppHandle, Manager};

/// Cât adunăm schimbările venite una după alta.
const SETTLE: Duration = Duration::from_millis(40);

pub struct Shell(Sender<()>);

/// Anunță că s-a schimbat ceva. Se poate chema de oriunde, oricât de des.
pub fn poke(app: &AppHandle) {
    // Cât aplicația încă pornește, starea nu există; `start` face prima citire.
    if let Some(shell) = app.try_state::<Shell>() {
        let _ = shell.0.send(());
    }
}

/// Pornește firul. `AppState` trebuie să existe deja.
pub fn start(app: &AppHandle, tray: Option<tray::Tray>) {
    let (tx, rx) = channel();
    let _ = tx.send(());
    app.manage(Shell(tx));
    let app = app.clone();
    std::thread::Builder::new()
        .name("natrix-shell".into())
        .spawn(move || run(&app, tray, &rx))
        .expect("nu pot porni firul pentru tray");
}

fn run(app: &AppHandle, mut tray: Option<tray::Tray>, rx: &Receiver<()>) {
    let mut overlay = overlay::Overlay::default();
    let mut local = None;
    while rx.recv().is_ok() {
        std::thread::sleep(SETTLE);
        while rx.try_recv().is_ok() {}
        let snapshot = snapshot(app, &mut local);
        if let Some(t) = &mut tray {
            t.update(snapshot.tray());
        }
        overlay.update(app, &snapshot);
    }
}

/// Citește starea. `local` ține minte titlul ultimei piese locale, ca să nu
/// întrebăm biblioteca la fiecare pauză.
fn snapshot(app: &AppHandle, local: &mut Option<(TrackId, Track)>) -> Snapshot {
    let state = app.state::<AppState>();
    let voice = state.net.voice.status();
    let mut s = Snapshot {
        in_voice: voice.state == VoiceState::Connected,
        muted: voice.muted,
        deafened: voice.deafened,
        ..Default::default()
    };
    let me = state
        .net
        .client
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|c| c.status().device_id);
    if let Some(room) = state.net.room.lock().unwrap().as_ref() {
        s.room = Some((room.code.clone(), room.members.len()));
        s.playing = room
            .playback
            .as_ref()
            .is_some_and(|p| !p.paused && !p.waiting);
        s.track = room.current_item().map(|q| Track {
            title: q.track.title.clone(),
            artist: q.track.artist.clone(),
        });
        for v in room.voice.iter().filter(|v| v.speaking) {
            s.speaking |= Some(&v.device_id) == me.as_ref();
            if let Some(m) = room.members.iter().find(|m| m.device_id == v.device_id) {
                s.speakers.push(m.name.clone());
            }
        }
        return s;
    }
    let player = state.player.lock().unwrap().clone();
    let id = match player {
        PlayerState::Idle => return s,
        PlayerState::Buffering { track_id } => track_id,
        PlayerState::Playing { track_id, .. } => {
            s.playing = true;
            track_id
        }
        PlayerState::Paused { track_id, .. } => track_id,
    };
    if local.as_ref().is_none_or(|(known, _)| *known != id) {
        let found = state.library.lock().unwrap().track(&id).ok().flatten();
        *local = found.map(|t| {
            let track = Track {
                title: t.track.title,
                artist: t.track.artist,
            };
            (id, track)
        });
    }
    s.track = local.as_ref().map(|(_, t)| t.clone());
    s
}
