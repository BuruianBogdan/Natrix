//! Carcasa Tauri a aplicației Natrix.
//!
//! Regula de aur: aici stau DOAR comenzile Tauri, pluginurile și starea
//! aplicației. Logica reală (audio, bibliotecă, mai târziu sincronizare)
//! trăiește în crate-urile din `crates/`, care nu depind de Tauri.

mod audio_settings;
mod commands;
mod room;
mod settings;
mod voice;

use natrix_audio::{AudioEvent, AudioHandle, DeviceChoice, NativeOutput, VoiceBus};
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
    library: Mutex<natrix_library::Library>,
    /// Telecomanda motorului audio (actorul rulează pe firul lui).
    audio: AudioHandle,
    /// Canalul prin care trimitem evenimentele player-ului către UI.
    /// `Arc` pentru că îl folosește și firul care transmite evenimentele.
    player_channel: Arc<Mutex<Option<Channel<AudioEvent>>>>,
    /// `true` cât timp rulează o scanare (nu pornim două simultan).
    scanning: Arc<AtomicBool>,
    /// Conexiunea cu serverul, camera curentă și setările locale.
    net: room::NetState,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Loguri în terminal; `RUST_LOG=debug npm run tauri dev` pentru detalii.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,natrix=debug".into()),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // `NATRIX_DATA_DIR` permite rularea mai multor instanțe pe același
            // calculator, fiecare cu datele ei (bibliotecă, nume, identitate).
            let data_dir = match std::env::var_os("NATRIX_DATA_DIR") {
                Some(dir) => PathBuf::from(dir),
                None => app.path().app_data_dir()?,
            };
            std::fs::create_dir_all(&data_dir)?;
            let db_path = data_dir.join("library.db");
            tracing::info!("biblioteca: {}", db_path.display());
            let library = natrix_library::Library::open(&db_path)?;

            // Pornim actorul audio. Dispozitivul de ieșire se deschide ÎN
            // firul audio (vezi comentariile din crates/audio/src/lib.rs).
            // Motorul audio propriu, pe placa de sunet aleasă în setări.
            let device = settings::Settings::load(&data_dir.join("settings.json")).output_device;
            // Prin `voice_bus`, vocea prietenilor intră în același mixer.
            let voice_bus = VoiceBus::default();
            let bus = voice_bus.clone();
            let (audio, events, _thread) = natrix_audio::spawn(move || {
                NativeOutput::open_with_voice(DeviceChoice::System(device), bus)
            });

            let net = room::NetState::new(
                data_dir.join("settings.json"),
                audio.clone(),
                db_path.clone(),
                app.handle().clone(),
                voice_bus,
            );
            let player_channel = Arc::new(Mutex::new(None));
            forward_player_events(
                events,
                Arc::clone(&player_channel),
                Arc::clone(&net.pending_ready),
                Arc::clone(&net.client),
            );

            // Offset-ul de latență salvat se aplică de la pornire.
            audio.send(natrix_audio::Command::SetLatency(
                net.settings.lock().unwrap().output_latency_ms,
            ));

            let state = AppState {
                db_path,
                library: Mutex::new(library),
                audio,
                player_channel,
                scanning: Arc::new(AtomicBool::new(false)),
                net,
            };
            // La pornire re-scanăm folderele în fundal (doar fișierele
            // noi/modificate sunt re-hash-uite, deci e rapid).
            commands::start_scan(app.handle().clone(), &state, None);
            app.manage(state);
            app.manage(audio_settings::CalibrationState::default());

            // Ne conectăm la server (dacă avem deja un nume). Clientul de
            // rețea are nevoie de runtime-ul tokio, deci îl pornim dintr-un task.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                handle.state::<AppState>().net.start();
            });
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
            room::get_profile,
            room::set_display_name,
            room::set_server_url,
            room::create_room,
            room::join_room,
            room::leave_room,
            room::get_connection_status,
            room::get_room,
            room::subscribe_room,
            room::room_play,
            room::room_pause,
            room::room_resume,
            room::room_seek,
            room::room_skip,
            room::room_add,
            room::room_remove,
            room::room_move,
            room::room_set_host_only,
            audio_settings::get_output_latency,
            audio_settings::set_output_latency,
            audio_settings::start_calibration,
            audio_settings::calibration_tap,
            audio_settings::finish_calibration,
            audio_settings::list_output_devices,
            audio_settings::get_output_device,
            audio_settings::set_output_device,
            voice::voice_join,
            voice::voice_leave,
            voice::voice_set_muted,
            voice::voice_set_deafened,
            voice::voice_test_start,
            voice::voice_test_stop,
            voice::voice_ptt,
            voice::voice_level,
            voice::get_voice_status,
            voice::get_voice_stats,
            voice::get_voice_settings,
            voice::set_voice_settings,
            voice::list_input_devices,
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
    pending_ready: Arc<Mutex<Option<natrix_jam::PendingReady>>>,
    net: Arc<Mutex<Option<natrix_net::NetClient>>>,
) {
    std::thread::Builder::new()
        .name("natrix-audio-events".into())
        .spawn(move || {
            for event in events {
                match &event {
                    AudioEvent::Error { message } => tracing::warn!("audio: {message}"),
                    // Piesa pentru starea Waiting e încărcată: răspundem `Ready`.
                    AudioEvent::Prepared { track_id } => {
                        natrix_jam::on_prepared(track_id, &pending_ready, &net)
                    }
                    _ => {}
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
