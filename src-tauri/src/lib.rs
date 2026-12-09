//! Carcasa Tauri a aplicației Canario.
//!
//! Regula de aur: aici stau DOAR comenzile Tauri, pluginurile și starea
//! aplicației. Logica reală (audio, bibliotecă, mai târziu sincronizare)
//! trăiește în crate-urile din `crates/`, care nu depind de Tauri.

mod commands;

use canario_audio::{AudioEvent, AudioHandle, RodioOutput};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use tauri::Manager;
use tauri::ipc::Channel;

/// Starea globală a aplicației, accesibilă din orice comandă prin
/// `tauri::State<AppState>`.
pub struct AppState {
    /// Unde e fișierul SQLite al bibliotecii.
    db_path: PathBuf,
    /// Conexiunea pentru citiri rapide din comenzi (listă, căutare).
    /// Scanările își deschid conexiune proprie pe alt fir (vezi `commands`).
    library: Mutex<canario_library::Library>,
    /// Telecomanda motorului audio (actorul rulează pe firul lui).
    audio: AudioHandle,
    /// Canalul prin care trimitem evenimentele player-ului către UI.
    /// `Arc` pentru că îl folosește și firul care transmite evenimentele.
    player_channel: Arc<Mutex<Option<Channel<AudioEvent>>>>,
    /// `true` cât timp rulează o scanare (nu pornim două simultan).
    scanning: Arc<AtomicBool>,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Loguri în terminal; `RUST_LOG=debug npm run tauri dev` pentru detalii.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,canario=debug".into()),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let db_path = data_dir.join("library.db");
            tracing::info!("biblioteca: {}", db_path.display());
            let library = canario_library::Library::open(&db_path)?;

            // Pornim actorul audio. Dispozitivul de ieșire se deschide ÎN
            // firul audio (vezi comentariile din crates/audio/src/lib.rs).
            let (audio, events, _thread) = canario_audio::spawn(RodioOutput::open_default);

            let player_channel = Arc::new(Mutex::new(None));
            forward_player_events(events, Arc::clone(&player_channel));

            let state = AppState {
                db_path,
                library: Mutex::new(library),
                audio,
                player_channel,
                scanning: Arc::new(AtomicBool::new(false)),
            };
            // La pornire re-scanăm folderele în fundal (doar fișierele
            // noi/modificate sunt re-hash-uite, deci e rapid).
            commands::start_scan(app.handle().clone(), &state, None);
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::core_version,
            commands::add_folder,
            commands::get_library,
            commands::search_library,
            commands::get_cover,
            commands::subscribe_player,
            commands::play_track,
            commands::pause,
            commands::resume,
            commands::stop,
            commands::seek,
            commands::set_volume,
            commands::next,
            commands::previous,
        ])
        .run(tauri::generate_context!())
        .expect("eroare la pornirea aplicației Tauri");
}

/// Un fir mic care preia evenimentele actorului audio și le trimite UI-ului
/// prin `Channel`. Channel-urile Tauri sunt rapide și păstrează ordinea,
/// spre deosebire de evenimentele obișnuite (vezi docs/PLAN.md).
fn forward_player_events(
    events: Receiver<AudioEvent>,
    channel: Arc<Mutex<Option<Channel<AudioEvent>>>>,
) {
    std::thread::Builder::new()
        .name("canario-audio-events".into())
        .spawn(move || {
            for event in events {
                if let AudioEvent::Error { message } = &event {
                    tracing::warn!("audio: {message}");
                }
                if let Some(ch) = channel.lock().unwrap().as_ref() {
                    // Dacă fereastra s-a reîncărcat, canalul vechi nu mai
                    // e valid; UI-ul se va abona din nou.
                    let _ = ch.send(event);
                }
            }
        })
        .expect("nu pot porni firul de evenimente audio");
}
