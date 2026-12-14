//! Linkurile `natrix://join/<cod>`: deschid aplicația direct în cameră.

use crate::{AppState, window};
use natrix_desktop::link;
use serde::{Deserialize, Serialize};
use tauri::{App, AppHandle, Emitter, Manager};
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_plugin_opener::OpenerExt;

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

/// Invitația într-o cameră: linkul și codul lui QR.
#[derive(Serialize)]
pub struct Invite {
    link: String,
    qr: Option<link::Qr>,
}

#[tauri::command]
pub fn invite(code: String) -> Invite {
    let link = link::invite(&code);
    Invite {
        qr: link::qr(&link),
        link,
    }
}

/// Paginile pe care le poate deschide interfața: doar cele de aici.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Page {
    Repo,
    Issues,
    Tailscale,
    /// Setările sistemului, la permisiunea de microfon.
    MicPermission,
}

#[tauri::command]
pub async fn open_page(app: AppHandle, page: Page) -> Result<(), String> {
    let url = match page {
        Page::Repo => env!("CARGO_PKG_REPOSITORY").to_string(),
        Page::Issues => concat!(env!("CARGO_PKG_REPOSITORY"), "/issues/new").to_string(),
        Page::Tailscale => "https://tailscale.com/download".into(),
        Page::MicPermission if cfg!(target_os = "macos") => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone".into()
        }
        Page::MicPermission if cfg!(windows) => "ms-settings:privacy-microphone".into(),
        Page::MicPermission => {
            return Err("Deschide setările de sunet ale sistemului și permite microfonul.".into());
        }
    };
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| format!("Nu pot deschide pagina: {e}"))
}
