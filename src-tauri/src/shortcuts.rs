//! Scurtăturile globale: înregistrarea în sistem și ce face fiecare.
//! Regulile (ce combinații sunt permise, conflicte) sunt în `natrix-desktop`.

use crate::{AppState, commands, room};
use natrix_audio::{Command, PlayerState};
use natrix_desktop::shortcuts::{Action, Chord, Os, Shortcuts};
use natrix_net::RoomRequest;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

type CmdResult<T> = Result<T, String>;

/// Cu cât se schimbă volumul la o apăsare.
const VOLUME_STEP: f32 = 0.05;

/// Ce e înregistrat acum în sistem.
#[derive(Default)]
pub struct Registered {
    active: Mutex<Vec<Shortcut>>,
    errors: Mutex<HashMap<Action, String>>,
}

/// Face acțiunea, oriunde ar fi fereastra. O folosesc și scurtăturile, și tray-ul.
pub fn perform(app: &AppHandle, action: Action) {
    let state = app.state::<AppState>();
    let voice = &state.net.voice;
    let result = match action {
        // Push-to-talk are și apăsare, și eliberare: se tratează în `on_key`.
        Action::PushToTalk => Ok(()),
        Action::ToggleMute => {
            let s = voice.status();
            voice.set_muted(!(s.muted || s.deafened));
            Ok(())
        }
        Action::ToggleDeafen => {
            voice.set_deafened(!voice.status().deafened);
            Ok(())
        }
        Action::PlayPause => play_pause(&state),
        Action::Skip if state.net.room.lock().unwrap().is_some() => {
            room::room_request(&state, RoomRequest::Skip)
        }
        Action::Skip => commands::send(&state, Command::Next),
        Action::VolumeDown => change_volume(app, &state, -VOLUME_STEP),
        Action::VolumeUp => change_volume(app, &state, VOLUME_STEP),
    };
    if let Err(e) = result {
        tracing::warn!("{}: {e}", action.label());
    }
}

/// Ca butonul din interfață: în cameră cere serverului, altfel direct playerului.
fn play_pause(state: &AppState) -> CmdResult<()> {
    let room = state.net.room.lock().unwrap().as_ref().map(|r| {
        let p = r.playback.as_ref();
        p.map(|p| (p.paused, p.waiting))
    });
    match room {
        Some(None) => room::room_request(state, RoomRequest::Play(None)),
        Some(Some((_, true))) => Ok(()), // se încarcă la toți
        Some(Some((true, _))) => room::room_request(state, RoomRequest::Resume),
        Some(Some((false, _))) => room::room_request(state, RoomRequest::Pause),
        None => match *state.player.lock().unwrap() {
            PlayerState::Playing { .. } => commands::send(state, Command::Pause),
            PlayerState::Paused { .. } => commands::send(state, Command::Resume),
            _ => Ok(()),
        },
    }
}

fn change_volume(app: &AppHandle, state: &AppState, step: f32) -> CmdResult<()> {
    let volume = {
        let mut s = state.net.settings.lock().unwrap();
        s.music_volume = (s.music_volume + step).clamp(0.0, 1.0);
        s.music_volume
    };
    commands::send(state, Command::SetVolume(volume))?;
    let _ = app.emit("player://volume", volume);
    state.net.save()
}

fn on_key(app: &AppHandle, action: Action, pressed: bool) {
    if action == Action::PushToTalk {
        app.state::<AppState>().net.voice.set_ptt_pressed(pressed);
    } else if pressed {
        perform(app, action);
    }
}

/// Scoate tot ce e înregistrat. Trebuie chemată de pe firul principal (ca și
/// `register`): pluginul ține un lock cât așteaptă firul principal, deci de pe
/// alt fir s-ar putea bloca cu o scurtătură apăsată chiar atunci.
fn unregister(app: &AppHandle) {
    for s in app.state::<Registered>().active.lock().unwrap().drain(..) {
        if let Err(e) = app.global_shortcut().unregister(s) {
            tracing::warn!("nu pot elibera scurtătura {s}: {e}");
        }
    }
    // Dacă tasta de vorbit era ținută, nu mai aflăm când se ridică.
    app.state::<AppState>().net.voice.set_ptt_pressed(false);
}

/// Înregistrează în sistem scurtăturile din setări. Ce nu se poate (ocupată de
/// alt program) apare ca eroare lângă acțiune; restul merg.
pub fn register(app: &AppHandle) {
    unregister(app);
    let list = {
        let state = app.state::<AppState>();
        let s = state.net.settings.lock().unwrap();
        s.desktop.shortcuts.registrations(Os::current())
    };
    let registered = app.state::<Registered>();
    let mut active = Vec::new();
    let mut errors = HashMap::new();
    for r in list {
        let action = r.action;
        let result = to_shortcut(&r.chord).and_then(|s| {
            app.global_shortcut()
                .on_shortcut(s, move |app, _, event| {
                    on_key(app, action, event.state == ShortcutState::Pressed)
                })
                .map_err(|e| e.to_string())?;
            Ok(s)
        });
        match result {
            Ok(s) => active.push(s),
            Err(e) if r.variant => tracing::debug!("{} (variantă): {e}", r.chord),
            Err(e) => {
                tracing::warn!("{} nu poate fi înregistrată: {e}", r.chord);
                errors.insert(action, "ocupată de alt program; alege alta".into());
            }
        }
    }
    *registered.active.lock().unwrap() = active;
    *registered.errors.lock().unwrap() = errors;
}

fn to_shortcut(chord: &Chord) -> Result<Shortcut, String> {
    chord
        .to_string()
        .parse::<Shortcut>()
        .map_err(|e| e.to_string())
}

/// O acțiune, pentru lista din setări.
#[derive(Serialize)]
pub struct ShortcutView {
    action: Action,
    label: &'static str,
    /// Forma din `Chord` („Control+Shift+F6"); `None` = fără scurtătură.
    chord: Option<String>,
    error: Option<String>,
}

// Comenzile care înregistrează sunt sincrone intenționat: Tauri le rulează pe
// firul principal (vezi `unregister`).

#[tauri::command]
pub fn get_shortcuts(
    state: State<'_, AppState>,
    registered: State<'_, Registered>,
) -> Vec<ShortcutView> {
    let s = state.net.settings.lock().unwrap();
    let errors = registered.errors.lock().unwrap();
    Action::ALL
        .into_iter()
        .map(|action| ShortcutView {
            action,
            label: action.label(),
            chord: s.desktop.shortcuts.get(action).map(Chord::to_string),
            error: errors.get(&action).cloned(),
        })
        .collect()
}

/// Schimbă (sau șterge, cu `None`) o scurtătură. Eroarea spune de ce nu se poate.
#[tauri::command]
pub fn set_shortcut(
    app: AppHandle,
    state: State<'_, AppState>,
    action: Action,
    chord: Option<String>,
) -> CmdResult<()> {
    let chord = chord
        .map(|c| c.parse::<Chord>())
        .transpose()
        .map_err(|e| e.to_string())?;
    state
        .net
        .settings
        .lock()
        .unwrap()
        .desktop
        .shortcuts
        .set(action, chord, Os::current())
        .map_err(|e| e.to_string())?;
    register(&app);
    state.net.save()
}

#[tauri::command]
pub fn reset_shortcuts(app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    state.net.settings.lock().unwrap().desktop.shortcuts = Shortcuts::default();
    register(&app);
    state.net.save()
}

/// Cât alegi o combinație nouă, scurtăturile sunt oprite: altfel sistemul ar
/// „înghiți" chiar tasta pe care vrei s-o alegi.
#[tauri::command]
pub fn pause_shortcuts(app: AppHandle, paused: bool) {
    if paused {
        unregister(&app);
    } else {
        register(&app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pluginul_intelege_toate_tastele_acceptate() {
        let keys = [
            "KeyA",
            "KeyZ",
            "Digit0",
            "Digit9",
            "F1",
            "F24",
            "Numpad0",
            "NumpadAdd",
            "NumpadSubtract",
            "NumpadMultiply",
            "NumpadDivide",
            "NumpadDecimal",
            "Backquote",
            "Backslash",
            "BracketLeft",
            "BracketRight",
            "Comma",
            "Equal",
            "Minus",
            "Period",
            "Quote",
            "Semicolon",
            "Slash",
            "Space",
            "Insert",
            "Delete",
            "Home",
            "End",
            "PageUp",
            "PageDown",
            "ArrowUp",
            "ArrowDown",
            "ArrowLeft",
            "ArrowRight",
            "Pause",
            "ScrollLock",
        ];
        for key in keys {
            let chord: Chord = format!("Control+Alt+Shift+Super+{key}").parse().unwrap();
            assert!(to_shortcut(&chord).is_ok(), "{key}");
        }
    }
}
