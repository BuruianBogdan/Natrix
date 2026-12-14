//! Overlay-ul: o fereastră separată, transparentă, mereu deasupra, prin care
//! trec click-urile. Nu atinge jocul în niciun fel (fără injecție), deci
//! anti-cheat-ul nu are ce vedea. Prețul: nu apare peste jocurile care rulează
//! în fullscreen exclusiv, ci doar peste cele windowed / borderless.

use crate::AppState;
use natrix_desktop::overlay::{Corner, OverlaySettings, Rect, place};
use natrix_desktop::view::{OverlayView, Snapshot, Track};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

const LABEL: &str = "overlay";

#[derive(Default)]
pub struct OverlayState {
    /// Exemplu afișat cât e deschisă fila din setări.
    preview: AtomicBool,
    /// Ultimul conținut, pentru când webview-ul abia s-a încărcat.
    view: Mutex<Option<OverlayView>>,
}

/// Fereastra, văzută de firul `natrix-shell` (creată doar cât e nevoie: un
/// webview în plus înseamnă zeci de MB).
#[derive(Default)]
pub struct Overlay {
    window: Option<WebviewWindow>,
    placed: Option<Rect>,
    visible: bool,
    shown: Option<OverlayView>,
}

impl Overlay {
    pub fn update(&mut self, app: &AppHandle, snapshot: &Snapshot) {
        let state = app.state::<OverlayState>();
        let settings = {
            let app_state = app.state::<AppState>();
            let s = app_state.net.settings.lock().unwrap();
            s.desktop.overlay.clamped()
        };
        if !settings.enabled {
            if let Some(w) = self.window.take() {
                let _ = w.destroy();
            }
            *self = Self::default();
            return;
        }
        let preview = state.preview.load(Ordering::Relaxed);
        let view = view(snapshot, &settings, preview);
        if self.shown.as_ref() != Some(&view) {
            *state.view.lock().unwrap() = Some(view.clone());
            let _ = app.emit_to(LABEL, "overlay://view", &view);
            self.shown = Some(view.clone());
        }
        if let Err(e) = self.apply(app, &settings, &view) {
            tracing::warn!("overlay: {e}");
        }
    }

    fn apply(
        &mut self,
        app: &AppHandle,
        settings: &OverlaySettings,
        view: &OverlayView,
    ) -> tauri::Result<()> {
        if self.window.is_none() {
            self.window = Some(create(app)?);
        }
        let Some(w) = &self.window else { return Ok(()) };
        if let Some(m) = w.primary_monitor()? {
            // Fără bara de meniu și taskbar.
            let area = m.work_area();
            let monitor = Rect {
                x: area.position.x,
                y: area.position.y,
                width: area.size.width,
                height: area.size.height,
            };
            let rect = place(monitor, m.scale_factor(), settings);
            if self.placed != Some(rect) {
                w.set_size(PhysicalSize::new(rect.width, rect.height))?;
                w.set_position(PhysicalPosition::new(rect.x, rect.y))?;
                self.placed = Some(rect);
            }
        }
        // Fără conținut, fereastra dispare de tot: nici sistemul nu mai are ce
        // compune peste joc.
        let visible = view.track.is_some() || !view.speakers.is_empty();
        if visible != self.visible {
            if visible {
                w.show()?
            } else {
                w.hide()?
            }
            self.visible = visible;
        }
        Ok(())
    }
}

fn create(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let w = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(LABEL.into()))
        .title("Natrix – overlay")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .focused(false)
        .focusable(false)
        .visible(false)
        .build()?;
    w.set_ignore_cursor_events(true)?;
    Ok(w)
}

fn view(s: &Snapshot, settings: &OverlaySettings, preview: bool) -> OverlayView {
    let mut view = OverlayView {
        // În pauză, piesa nu mai e o informație de ținut peste joc.
        track: s.track.clone().filter(|_| s.playing),
        speakers: s.speakers.clone(),
        scale: settings.scale,
        opacity: settings.opacity,
        right: matches!(settings.corner, Corner::TopRight | Corner::BottomRight),
        bottom: matches!(settings.corner, Corner::BottomLeft | Corner::BottomRight),
        center: settings.corner == Corner::TopCenter,
    };
    if preview {
        view.track.get_or_insert_with(|| Track {
            title: "Piesa curentă".into(),
            artist: Some("Artist".into()),
        });
        if view.speakers.is_empty() {
            view.speakers.push("Un prieten".into());
        }
    }
    view
}

/// Ce are de desenat overlay-ul (la încărcare; apoi vine `overlay://view`).
#[tauri::command]
pub fn get_overlay_view(state: State<'_, OverlayState>) -> Option<OverlayView> {
    state.view.lock().unwrap().clone()
}

/// Fila de setări e deschisă: arătăm un exemplu, ca să ai ce poziționa.
#[tauri::command]
pub fn overlay_preview(app: AppHandle, state: State<'_, OverlayState>, on: bool) {
    state.preview.store(on, Ordering::Relaxed);
    crate::shell::poke(&app);
}
