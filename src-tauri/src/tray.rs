//! Iconița din tray (bara de meniu pe macOS) și meniul ei.

use crate::{shortcuts, window};
use natrix_desktop::badge;
use natrix_desktop::shortcuts::Action;
use natrix_desktop::view::{Snapshot, TrayView};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Emitter, Wry};

const ICON: Image<'_> = tauri::include_image!("icons/64x64.png");

pub struct Tray {
    icon: TrayIcon,
    play: MenuItem<Wry>,
    skip: MenuItem<Wry>,
    mute: CheckMenuItem<Wry>,
    deafen: CheckMenuItem<Wry>,
    room: MenuItem<Wry>,
    /// Ce e afișat acum.
    shown: TrayView,
}

/// Creează iconița. Pe unele sisteme Linux nu există tray: atunci dă eroare,
/// iar aplicația merge fără el (și închiderea ferestrei o oprește).
pub fn create(app: &App) -> tauri::Result<Tray> {
    let shown = Snapshot::default().tray();
    let item =
        |id: &str, text: &str, enabled| MenuItem::with_id(app, id, text, enabled, None::<&str>);
    let check =
        |id: &str, text: &str| CheckMenuItem::with_id(app, id, text, true, false, None::<&str>);
    let play = item("play", shown.play_label, false)?;
    let skip = item("skip", "Piesa următoare", false)?;
    let mute = check("mute", "Microfon pe mut")?;
    let deafen = check("deafen", "Deafen (nu auzi pe nimeni)")?;
    let room = item("room", &shown.room_label, false)?;
    let open = item("open", "Deschide Natrix", true)?;
    let quit = item("quit", "Ieșire", true)?;
    let separator = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(
        app,
        &[
            &play,
            &skip,
            &separator()?,
            &mute,
            &deafen,
            &separator()?,
            &room,
            &open,
            &separator()?,
            &quit,
        ],
    )?;
    let icon = TrayIconBuilder::with_id("natrix")
        .icon(ICON)
        .tooltip(&shown.tooltip)
        .menu(&menu)
        // Pe Windows, click stânga deschide fereastra, ca la alte aplicații.
        .show_menu_on_left_click(cfg!(target_os = "macos"))
        .on_menu_event(|app, event| on_menu(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
                && !cfg!(target_os = "macos")
            {
                window::show(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(Tray {
        icon,
        play,
        skip,
        mute,
        deafen,
        room,
        shown,
    })
}

fn on_menu(app: &AppHandle, id: &str) {
    match id {
        "play" => shortcuts::perform(app, Action::PlayPause),
        "skip" => shortcuts::perform(app, Action::Skip),
        "mute" => shortcuts::perform(app, Action::ToggleMute),
        "deafen" => shortcuts::perform(app, Action::ToggleDeafen),
        "room" => {
            window::show(app);
            let _ = app.emit("ui://screen", "rooms");
        }
        "open" => window::show(app),
        "quit" => app.exit(0),
        _ => {}
    }
    // Sistemul bifează singur elementul apăsat; îl aducem la starea reală.
    crate::shell::poke(app);
}

impl Tray {
    /// Actualizează doar ce s-a schimbat.
    pub fn update(&mut self, view: TrayView) {
        let old = &self.shown;
        if let Err(e) = self.apply(old, &view) {
            tracing::warn!("nu pot actualiza tray-ul: {e}");
        }
        self.shown = view;
    }

    fn apply(&self, old: &TrayView, new: &TrayView) -> tauri::Result<()> {
        if old.badge != new.badge {
            let pixels = badge::draw(ICON.rgba(), ICON.width(), new.badge);
            let icon = Image::new_owned(pixels, ICON.width(), ICON.height());
            self.icon.set_icon(Some(icon))?;
        }
        if old.tooltip != new.tooltip {
            self.icon.set_tooltip(Some(&new.tooltip))?;
        }
        if old.play_label != new.play_label {
            self.play.set_text(new.play_label)?;
        }
        if old.can_play != new.can_play {
            self.play.set_enabled(new.can_play)?;
            self.skip.set_enabled(new.can_play)?;
        }
        // Bifele se pun mereu: un click le schimbă singur, fără să știm noi.
        self.mute.set_checked(new.muted)?;
        self.deafen.set_checked(new.deafened)?;
        if old.room_label != new.room_label {
            self.room.set_text(&new.room_label)?;
            self.room
                .set_enabled(new.room_label.starts_with("Camera"))?;
        }
        Ok(())
    }
}
