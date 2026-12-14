//! Notificările sistemului: rare, fără sunet, doar când nu te uiți la Natrix.

use crate::{AppState, window};
use natrix_desktop::notice::Notice;
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;

pub fn show(app: &AppHandle, notice: &Notice) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let settings = state.net.settings.lock().unwrap().desktop.notices;
    if !notice.enabled(&settings) || window::in_front(app) {
        return;
    }
    let (title, body) = notice.text();
    send(app, &title, &body);
}

/// La prima închidere a ferestrei explicăm unde a dispărut aplicația.
pub fn tray_hint(app: &AppHandle) {
    let state = app.state::<AppState>();
    {
        let mut s = state.net.settings.lock().unwrap();
        if std::mem::replace(&mut s.desktop.tray_hint_shown, true) {
            return;
        }
    }
    if let Err(e) = state.net.save() {
        tracing::warn!("{e}");
    }
    let place = if cfg!(target_os = "macos") {
        "bara de meniu"
    } else {
        "zona de notificări"
    };
    send(
        app,
        "Natrix rămâne pornit",
        &format!("Îl găsești în {place}. Poți schimba asta din Setări → Fundal."),
    );
}

fn send(app: &AppHandle, title: &str, body: &str) {
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        tracing::warn!("notificarea nu a putut fi afișată: {e}");
    }
}
