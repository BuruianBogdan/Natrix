//! Comenzile pentru setările de fundal: tray, pornire cu sistemul, notificări
//! și overlay.

use crate::AppState;
use natrix_desktop::notice::NoticeSettings;
use natrix_desktop::overlay::OverlaySettings;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tauri_plugin_autostart::ManagerExt;

type CmdResult<T> = Result<T, String>;

/// Ce vede interfața.
#[derive(Serialize, Deserialize)]
pub struct DesktopPrefs {
    close_to_tray: bool,
    notices: NoticeSettings,
    overlay: OverlaySettings,
}

#[tauri::command]
pub fn get_desktop_settings(state: State<'_, AppState>) -> DesktopPrefs {
    let s = state.net.settings.lock().unwrap();
    DesktopPrefs {
        close_to_tray: s.desktop.close_to_tray,
        notices: s.desktop.notices,
        overlay: s.desktop.overlay,
    }
}

#[tauri::command]
pub fn set_desktop_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: DesktopPrefs,
) -> CmdResult<()> {
    {
        let mut s = state.net.settings.lock().unwrap();
        s.desktop.close_to_tray = settings.close_to_tray;
        s.desktop.notices = settings.notices;
        s.desktop.overlay = settings.overlay.clamped();
    }
    crate::shell::poke(&app);
    state.net.save()
}

/// Pornirea cu sistemul nu se ține în `settings.json`: adevărul e la sistem
/// (utilizatorul o poate opri și de acolo).
#[tauri::command]
pub async fn get_autostart(app: AppHandle) -> CmdResult<bool> {
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_autostart(app: AppHandle, enabled: bool) -> CmdResult<()> {
    let auto = app.autolaunch();
    if enabled {
        auto.enable()
    } else {
        auto.disable()
    }
    .map_err(|e| format!("nu pot schimba pornirea cu sistemul: {e}"))
}
