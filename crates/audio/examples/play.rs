//! Exemplu: redă fișierele date în linia de comandă, unul după altul (fără
//! pauză între ele), prin actorul audio real. Util ca test manual al motorului:
//!
//!     cargo run -p natrix-audio --example play -- piesa1.mp3 piesa2.flac
//!
//! `NATRIX_AUDIO_ENGINE=rodio` folosește motorul vechi (pentru comparație).

use natrix_audio::{AudioEvent, Command, QueueItem, spawn};
use natrix_core::TrackId;
use std::path::PathBuf;

fn main() {
    let items: Vec<QueueItem> = std::env::args()
        .skip(1)
        .map(|p| QueueItem {
            id: TrackId::from_content(p.as_bytes()),
            path: PathBuf::from(p),
        })
        .collect();
    if items.is_empty() {
        eprintln!("folosire: play <fișier>...");
        return;
    }

    let engine = std::env::var("NATRIX_AUDIO_ENGINE").unwrap_or_else(|_| "native".into());
    let (audio, events, _thread) = spawn(move || natrix_audio::open_engine(&engine, None));
    audio.send(Command::SetVolume(0.5));
    audio.send(Command::PlayQueue { items, start: 0 });

    // Afișăm evenimentele până când coada se termină (starea devine Idle).
    for event in events {
        match &event {
            AudioEvent::Position { .. } => {}
            other => println!("{other:?}"),
        }
        if let AudioEvent::StateChanged { state } = &event
            && *state == natrix_audio::PlayerState::Idle
        {
            break;
        }
    }
}
