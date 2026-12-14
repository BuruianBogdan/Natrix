//! Fereastra principală: arătat, ascuns în tray și modul economic.
//!
//! # Modul economic
//!
//! Cât fereastra nu se vede (ascunsă, minimizată sau acoperită complet de un
//! joc), interfața nu are pentru cine să deseneze. Atunci:
//! - interfața își oprește cronometrele și animațiile (`ui://power`);
//! - nu îi mai trimitem nimic prin `Channel`-uri, deci webview-ul doarme;
//! - motorul audio verifică drift-ul mai rar, iar rețeaua dă ping mai rar.
//!
//! La revenire, interfața își cere toată starea din nou (starea reală e
//! oricum în Rust), deci nu are cum să rămână în urmă.

use crate::AppState;
use natrix_audio::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow, WindowEvent};

const MAIN: &str = "main";

/// Ce spune webview-ul despre el (`document.hidden`): singurul care știe dacă
/// fereastra e acoperită complet de alta.
#[derive(Default)]
pub struct UiHidden(AtomicBool);

pub fn main(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(MAIN)
}

/// Aduce fereastra în față, oriunde ar fi.
pub fn show(app: &AppHandle) {
    let Some(w) = main(app) else { return };
    let _ = w.show();
    let _ = w.unminimize();
    let _ = w.set_focus();
    update_power(app);
}

/// Fereastra e în fața utilizatorului (deci nu are nevoie de notificări).
pub fn in_front(app: &AppHandle) -> bool {
    main(app).is_some_and(|w| w.is_focused().unwrap_or(false))
}

/// Închiderea ferestrei: ascunsă în tray sau ieșire, după setare.
pub fn on_event(window: &tauri::Window, event: &WindowEvent) {
    if window.label() != MAIN {
        return;
    }
    let app = window.app_handle();
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            let state = app.state::<AppState>();
            let to_tray = state.net.settings.lock().unwrap().desktop.close_to_tray;
            if !(to_tray && state.has_tray) {
                // Overlay-ul e și el o fereastră: fără asta ar ține aplicația vie.
                app.exit(0);
                return;
            }
            api.prevent_close();
            // Pe macOS, o fereastră fullscreen ascunsă lasă în urmă un ecran negru.
            if window.is_fullscreen().unwrap_or(false) {
                let _ = window.set_fullscreen(false);
            }
            let _ = window.hide();
            update_power(app);
            crate::notify::tray_hint(app);
        }
        WindowEvent::Resized(_) | WindowEvent::Focused(_) => update_power(app),
        _ => {}
    }
}

/// Recalculează modul economic și anunță pe toată lumea dacă s-a schimbat.
pub fn update_power(app: &AppHandle) {
    let Some(w) = main(app) else { return };
    let ui_hidden = app.state::<UiHidden>().0.load(Ordering::Relaxed);
    let low = ui_hidden || !w.is_visible().unwrap_or(true) || w.is_minimized().unwrap_or(false);
    let state = app.state::<AppState>();
    if state.net.low_power.swap(low, Ordering::Relaxed) == low {
        return;
    }
    tracing::debug!("mod economic: {low}");
    state.audio.send(Command::SetLowPower(low));
    if let Some(c) = state.net.client.lock().unwrap().as_ref() {
        c.set_low_power(low);
    }
    let _ = app.emit("ui://power", low);
}

/// Webview-ul anunță dacă se vede. Întoarce modul economic rezultat.
#[tauri::command]
pub fn set_ui_visible(
    app: AppHandle,
    state: State<'_, AppState>,
    ui: State<'_, UiHidden>,
    visible: bool,
) -> bool {
    ui.0.store(!visible, Ordering::Relaxed);
    update_power(&app);
    state.net.low_power.load(Ordering::Relaxed)
}
