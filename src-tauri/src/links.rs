//! Linkurile `natrix://join/<cod>`: deschid aplicația direct în cameră.

use crate::{AppState, window};
use natrix_desktop::link;
use tauri::{App, AppHandle, Emitter, Manager};
use tauri_plugin_deep_link::DeepLinkExt;

/// Ascultă linkurile și îl tratează pe cel cu care a fost pornită aplicația.
pub fn start(app: &App) {
    // Pe macOS schema e în Info.plist (doar aplicația împachetată). Pe Windows
    // și Linux o înregistrăm la pornire, ca să meargă și fără instalator.
    #[cfg(not(target_os = "macos"))]
    if let Err(e) = app.deep_link().register_all() {
        tracing::warn!("nu pot înregistra linkurile natrix://: {e}");
    }
    let handle = app.handle().clone();
    app.deep_link().on_open_url(move |event| {
        for url in event.urls() {
            open(&handle, url.as_str());
        }
    });
    if let Ok(Some(urls)) = app.deep_link().get_current() {
        for url in urls {
            open(app.handle(), url.as_str());
        }
    }
}

fn open(app: &AppHandle, url: &str) {
    window::show(app);
    let code = match link::parse(url) {
        Ok(code) => code,
        Err(e) => {
            tracing::warn!("link respins: {e}");
            let _ = app.emit("ui://error", e.to_string());
            return;
        }
    };
    let state = app.state::<AppState>();
    let current = state
        .net
        .room
        .lock()
        .unwrap()
        .as_ref()
        .map(|r| r.code.clone());
    match current {
        Some(c) if c == code => {}
        // Linkul poate veni de pe orice site: nu te scoatem din camera ta
        // fără să întrebăm.
        Some(_) => {
            let _ = app.emit("room://invite", code);
        }
        None => state.net.join_link(code),
    }
}

/// Linkul de invitație pentru camera dată.
#[tauri::command]
pub fn invite_link(code: String) -> String {
    link::invite(&code)
}
