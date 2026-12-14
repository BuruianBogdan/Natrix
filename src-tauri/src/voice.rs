//! Comenzile de voce: intrare / ieșire, mut, push-to-talk și setări.
//! Logica e în `natrix-voice`; aici doar o legăm de rețea și de interfață.

use crate::AppState;
use crate::settings::{Settings, VoiceSettings};
use natrix_audio::VoiceBus;
use natrix_net::NetClient;
use natrix_voice::{InputChoice, Voice, VoiceConfig, VoiceStats, VoiceStatus};
use serde::Serialize;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};

type CmdResult<T> = Result<T, String>;

/// Microfonul folosit. `NATRIX_FAKE_MIC=1` îl înlocuiește cu o voce sintetică
/// (măsurători și teste cu două instanțe pe același calculator).
fn input(device: Option<String>) -> InputChoice {
    if std::env::var_os("NATRIX_FAKE_MIC").is_some_and(|v| v == "1") {
        InputChoice::Fake(natrix_voice::capture::fake_speech())
    } else {
        InputChoice::System(device)
    }
}

/// Pornește actorul de voce (oprit până când utilizatorul intră în voce).
pub fn start(
    bus: VoiceBus,
    settings: &Settings,
    client: Arc<Mutex<Option<NetClient>>>,
    app: AppHandle,
) -> Voice {
    let config = VoiceConfig {
        bus,
        input: input(settings.voice.input_device.clone()),
        server_url: settings.server_url.clone(),
        send: Box::new(move |message| {
            if let Some(c) = client.lock().unwrap().as_ref() {
                c.voice(message);
            }
        }),
        on_status: Box::new(move |status| {
            let _ = app.emit("voice://status", status);
            crate::shell::poke(&app);
        }),
    };
    // Actorul e un task tokio; `block_on` ne dă doar runtime-ul.
    let voice = tauri::async_runtime::block_on(async { Voice::spawn(config) });
    voice.set_mode(settings.voice.mode);
    apply(&voice, &settings.voice);
    voice
}

/// Aplică setările care se pot schimba oricând, fără efecte secundare.
fn apply(voice: &Voice, s: &VoiceSettings) {
    let c = voice.controls();
    c.set_threshold_db(s.threshold_db);
    c.set_noise_suppression(s.noise_suppression);
    c.set_echo_cancellation(s.echo_cancellation);
    c.set_agc(s.agc);
    voice.set_duck_db(s.duck_db);
    voice.set_volumes(s.volumes.clone());
}

#[tauri::command]
pub fn voice_join(state: State<'_, AppState>) {
    state.net.voice.join();
}

#[tauri::command]
pub fn voice_leave(state: State<'_, AppState>) {
    state.net.voice.leave();
}

#[tauri::command]
pub fn voice_set_muted(state: State<'_, AppState>, muted: bool) {
    state.net.voice.set_muted(muted);
}

/// „Deafen": nu mai auzi pe nimeni și nu te mai aude nimeni.
#[tauri::command]
pub fn voice_set_deafened(state: State<'_, AppState>, deafened: bool) {
    state.net.voice.set_deafened(deafened);
}

/// Testul de microfon: înregistrează ~5 s, apoi le redă doar aici.
#[tauri::command]
pub fn voice_test_start(state: State<'_, AppState>) {
    state.net.voice.start_test();
}

/// Încheie înregistrarea mai devreme (sau oprește redarea).
#[tauri::command]
pub fn voice_test_stop(state: State<'_, AppState>) {
    state.net.voice.stop_test();
}

/// Tasta de push-to-talk a fost apăsată / ridicată.
#[tauri::command]
pub fn voice_ptt(state: State<'_, AppState>, pressed: bool) {
    state.net.voice.set_ptt_pressed(pressed);
}

#[tauri::command]
pub fn get_voice_status(state: State<'_, AppState>) -> VoiceStatus {
    state.net.voice.status()
}

/// Cifrele conexiunii de voce, pentru ecranul de Debug.
#[tauri::command]
pub fn get_voice_stats(state: State<'_, AppState>) -> Option<VoiceStats> {
    state.net.voice.stats()
}

/// Nivelul microfonului (UI-ul îl cere de câteva ori pe secundă cât e vizibil).
#[derive(Serialize)]
pub struct MicLevel {
    level_db: f32,
    transmitting: bool,
}

#[tauri::command]
pub fn voice_level(state: State<'_, AppState>) -> MicLevel {
    let c = state.net.voice.controls();
    MicLevel {
        level_db: c.level_db(),
        transmitting: c.transmitting(),
    }
}

#[tauri::command]
pub fn get_voice_settings(state: State<'_, AppState>) -> VoiceSettings {
    state.net.settings.lock().unwrap().voice.clone()
}

/// Salvează setările vocii și le aplică imediat.
#[tauri::command]
pub fn set_voice_settings(state: State<'_, AppState>, settings: VoiceSettings) -> CmdResult<()> {
    let old = {
        let mut s = state.net.settings.lock().unwrap();
        std::mem::replace(&mut s.voice, settings.clone())
    };
    let voice = &state.net.voice;
    if old.mode != settings.mode {
        voice.set_mode(settings.mode);
    }
    apply(voice, &settings);
    if old.input_device != settings.input_device {
        voice.set_input(input(settings.input_device));
    }
    state.net.save()
}

/// Microfoanele disponibile (pentru lista din setări).
#[tauri::command]
pub async fn list_input_devices() -> Vec<String> {
    natrix_voice::input_devices()
}
