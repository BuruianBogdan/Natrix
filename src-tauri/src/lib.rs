//! Carcasa Tauri a aplicației Canario.
//!
//! Regula de aur: aici stau DOAR comenzile Tauri, pluginurile și starea
//! aplicației. Logica reală (audio, sincronizare, rețea) trăiește în
//! crate-urile din `crates/`, care nu depind de Tauri și se testează separat.

use canario_audio::PlayerState;

/// Comandă de test: întoarce starea inițială a player-ului,
/// ca să verificăm că UI-ul poate vorbi cu nucleul Rust.
#[tauri::command]
fn player_state() -> PlayerState {
    PlayerState::default()
}

/// Comandă de test: versiunea nucleului.
#[tauri::command]
fn core_version() -> &'static str {
    canario_core::VERSION
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![player_state, core_version])
        .run(tauri::generate_context!())
        .expect("eroare la pornirea aplicației Tauri");
}
