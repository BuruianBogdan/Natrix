//! Comenzile Tauri apelate din UI cu `invoke("nume", { ... })`.
//!
//! Notă: comenzile marcate `async` rulează pe un fir din pool-ul Tauri, nu
//! pe firul principal (care desenează fereastra). Așa UI-ul nu îngheață.
//! Erorile se întorc ca `String`, pe care JS le primește la `catch`.

use crate::AppState;
use natrix_audio::{AudioEvent, Command, QueueItem};
use natrix_core::TrackId;
use natrix_library::{Library, LibraryTrack, ScanReport};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tauri::ipc::{Channel, Response};
use tauri::{AppHandle, Emitter, State};

type CmdResult<T> = Result<T, String>;

/// Progresul unei scanări (eveniment `library://scan-progress`).
#[derive(Clone, Serialize)]
struct ScanProgress {
    done: usize,
    total: usize,
}

#[tauri::command]
pub fn core_version() -> &'static str {
    natrix_core::VERSION
}

// ---------------------------------------------------------------- bibliotecă

/// Adaugă un folder și îl scanează în fundal. Se întoarce imediat; UI-ul
/// află de progres și de final prin evenimente (notificări rare => events).
#[tauri::command]
pub async fn add_folder(app: AppHandle, state: State<'_, AppState>, path: String) -> CmdResult<()> {
    let folder = PathBuf::from(path);
    state
        .library
        .lock()
        .unwrap()
        .add_folder(&folder)
        .map_err(|e| e.to_string())?;
    start_scan(app, &state, Some(folder));
    Ok(())
}

/// Pornește o scanare pe un fir separat: un anumit folder sau, cu `None`,
/// toate folderele cunoscute. Dacă rulează deja una, nu face nimic.
pub fn start_scan(app: AppHandle, state: &AppState, folder: Option<PathBuf>) {
    if state.scanning.swap(true, Ordering::SeqCst) {
        tracing::info!("scanare deja în curs");
        return;
    }
    let db_path = state.db_path.clone();
    let scanning = state.scanning.clone();

    std::thread::Builder::new()
        .name("natrix-scan".into())
        .spawn(move || {
            let result = (|| {
                // Conexiune proprie: nu blocăm conexiunea folosită de comenzi.
                let mut lib = Library::open(&db_path)?;
                let progress = |done, total| {
                    // Trimitem progresul doar din 10 în 10, ca să nu inundăm UI-ul.
                    if done == total || done % 10 == 0 {
                        let _ = app.emit("library://scan-progress", ScanProgress { done, total });
                    }
                };
                match &folder {
                    Some(f) => lib.scan_folder(f, progress),
                    None => lib.rescan_all(progress),
                }
            })();
            scanning.store(false, Ordering::SeqCst);
            match result {
                Ok(report) => {
                    tracing::info!("scanare gata: {report:?}");
                    let _ = app.emit("library://updated", report);
                }
                Err(e) => {
                    tracing::error!("scanare eșuată: {e}");
                    let _ = app.emit("library://updated", ScanReport::default());
                }
            }
        })
        .expect("nu pot porni firul de scanare");
}

#[tauri::command]
pub async fn get_library(state: State<'_, AppState>) -> CmdResult<Vec<LibraryTrack>> {
    state
        .library
        .lock()
        .unwrap()
        .tracks()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn search_library(
    state: State<'_, AppState>,
    query: String,
) -> CmdResult<Vec<LibraryTrack>> {
    state
        .library
        .lock()
        .unwrap()
        .search(&query)
        .map_err(|e| e.to_string())
}

/// Coperta ca octeți bruți (`Response` evită conversia lentă în JSON);
/// în JS vine ca `ArrayBuffer`. Fără copertă => eroare, UI-ul pune un placeholder.
#[tauri::command]
pub async fn get_cover(state: State<'_, AppState>, track_id: String) -> CmdResult<Response> {
    let id = TrackId::from_hex(&track_id).map_err(|e| e.to_string())?;
    let cover = state
        .library
        .lock()
        .unwrap()
        .cover(&id)
        .map_err(|e| e.to_string())?;
    cover
        .map(Response::new)
        .ok_or_else(|| "fără copertă".into())
}

// -------------------------------------------------------------------- player

/// UI-ul își dă canalul pe care vrea să primească evenimentele player-ului.
#[tauri::command]
pub fn subscribe_player(state: State<'_, AppState>, channel: Channel<AudioEvent>) {
    *state.player_channel.lock().unwrap() = Some(channel);
}

/// Redă `track_id`, cu `queue` (ID-urile din lista vizibilă) drept coadă,
/// ca să trecem automat la piesa următoare din listă.
#[tauri::command]
pub async fn play_track(
    state: State<'_, AppState>,
    track_id: String,
    queue: Vec<String>,
) -> CmdResult<()> {
    let lib = state.library.lock().unwrap();
    let mut items = Vec::with_capacity(queue.len());
    let mut start = 0;
    for hex in &queue {
        let id = TrackId::from_hex(hex).map_err(|e| e.to_string())?;
        if let Some(t) = lib.track(&id).map_err(|e| e.to_string())? {
            if *hex == track_id {
                start = items.len();
            }
            items.push(QueueItem { id, path: t.path });
        }
    }
    drop(lib);
    if items.is_empty() {
        return Err("piesa nu e în bibliotecă".into());
    }
    send(&state, Command::PlayQueue { items, start })
}

#[tauri::command]
pub fn pause(state: State<'_, AppState>) -> CmdResult<()> {
    send(&state, Command::Pause)
}

#[tauri::command]
pub fn resume(state: State<'_, AppState>) -> CmdResult<()> {
    send(&state, Command::Resume)
}

#[tauri::command]
pub fn stop(state: State<'_, AppState>) -> CmdResult<()> {
    send(&state, Command::Stop)
}

#[tauri::command]
pub fn seek(state: State<'_, AppState>, position_ms: u64) -> CmdResult<()> {
    send(&state, Command::Seek(position_ms))
}

#[tauri::command]
pub fn get_volume(state: State<'_, AppState>) -> f32 {
    state.net.settings.lock().unwrap().music_volume
}

/// `save = false` cât timp se trage de slider (nu scriem fișierul la fiecare pas).
#[tauri::command]
pub fn set_volume(state: State<'_, AppState>, volume: f32, save: bool) -> CmdResult<()> {
    let volume = volume.clamp(0.0, 1.0);
    state.net.settings.lock().unwrap().music_volume = volume;
    send(&state, Command::SetVolume(volume))?;
    if save { state.net.save() } else { Ok(()) }
}

#[tauri::command]
pub fn next(state: State<'_, AppState>) -> CmdResult<()> {
    send(&state, Command::Next)
}

#[tauri::command]
pub fn previous(state: State<'_, AppState>) -> CmdResult<()> {
    send(&state, Command::Previous)
}

/// Comenzile player-ului doar pun un mesaj în canal: durează microsecunde,
/// deci pot rula sincron.
pub fn send(state: &AppState, cmd: Command) -> CmdResult<()> {
    if state.audio.send(cmd) {
        Ok(())
    } else {
        Err("motorul audio nu rulează (placă de sunet indisponibilă?)".into())
    }
}
