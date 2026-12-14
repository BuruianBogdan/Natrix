//! Setările audio ale dispozitivului: offset-ul de latență și asistentul de
//! calibrare (metronom + apăsări; vezi `natrix_sync::estimate_latency`).

use crate::AppState;
use natrix_audio::Command;
use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::State;

type CmdResult<T> = Result<T, String>;

/// Limitele acceptate pentru offset (ms).
const MIN_LATENCY: i64 = -500;
const MAX_LATENCY: i64 = 1_000;

/// Metronomul de calibrare.
const BEATS: u32 = 16;
const WARMUP_BEATS: usize = 4;
const INTERVAL: Duration = Duration::from_millis(600);
const START_DELAY: Duration = Duration::from_millis(1_500);

/// O calibrare în curs: când au plecat bătăile și când a apăsat utilizatorul.
#[derive(Default)]
pub struct Calibration {
    origin: Option<Instant>,
    beats: Vec<Duration>,
    taps: Vec<Duration>,
}

pub type CalibrationState = Mutex<Calibration>;

#[tauri::command]
pub fn get_output_latency(state: State<'_, AppState>) -> i64 {
    state.net.settings.lock().unwrap().output_latency_ms
}

/// Setează (și salvează) offset-ul de latență; motorul audio îl aplică imediat.
#[tauri::command]
pub fn set_output_latency(state: State<'_, AppState>, latency_ms: i64) -> CmdResult<i64> {
    let latency = latency_ms.clamp(MIN_LATENCY, MAX_LATENCY);
    {
        let mut s = state.net.settings.lock().unwrap();
        s.output_latency_ms = latency;
        s.save(&state.net.settings_path)
            .map_err(|e| format!("nu pot salva setarea: {e}"))?;
    }
    state.audio.send(Command::SetLatency(latency));
    Ok(latency)
}

/// Informații pentru UI despre metronom.
#[derive(Serialize)]
pub struct CalibrationPlan {
    beats: u32,
    interval_ms: u64,
    starts_in_ms: u64,
    warmup_beats: usize,
}

/// Pornește metronomul de calibrare.
#[tauri::command]
pub fn start_calibration(
    state: State<'_, AppState>,
    calibration: State<'_, CalibrationState>,
) -> CalibrationPlan {
    let origin = Instant::now();
    let start = origin + START_DELAY;
    let mut c = calibration.lock().unwrap();
    c.origin = Some(origin);
    c.beats = (0..BEATS).map(|i| START_DELAY + INTERVAL * i).collect();
    c.taps.clear();
    state.audio.send(Command::Clicks {
        start,
        interval: INTERVAL,
        count: BEATS,
    });
    CalibrationPlan {
        beats: BEATS,
        interval_ms: INTERVAL.as_millis() as u64,
        starts_in_ms: START_DELAY.as_millis() as u64,
        warmup_beats: WARMUP_BEATS,
    }
}

/// Trei clicuri pe placa aleasă: „se aude?" (pasul de la prima pornire).
#[tauri::command]
pub fn play_test_sound(state: State<'_, AppState>) {
    state.audio.send(Command::Clicks {
        start: Instant::now() + Duration::from_millis(150),
        interval: Duration::from_millis(350),
        count: 3,
    });
}

/// Utilizatorul a auzit un clic (momentul îl notăm aici, în Rust).
#[tauri::command]
pub fn calibration_tap(calibration: State<'_, CalibrationState>) -> usize {
    let mut c = calibration.lock().unwrap();
    if let Some(origin) = c.origin {
        let t = origin.elapsed();
        c.taps.push(t);
    }
    c.taps.len()
}

/// Rezultatul calibrării, pentru UI.
#[derive(Serialize)]
pub struct CalibrationResult {
    latency_ms: f64,
    spread_ms: f64,
    taps_used: usize,
}

/// Calculează latența sugerată (nu o aplică; UI-ul întreabă întâi).
#[tauri::command]
pub fn finish_calibration(
    calibration: State<'_, CalibrationState>,
) -> CmdResult<CalibrationResult> {
    let mut c = calibration.lock().unwrap();
    let ms = |d: &Duration| d.as_secs_f64() * 1000.0;
    let beats: Vec<f64> = c.beats.iter().map(ms).collect();
    let taps: Vec<f64> = c.taps.iter().map(ms).collect();
    c.origin = None;
    let e = natrix_sync::estimate_latency(&beats, &taps, WARMUP_BEATS)
        .ok_or("Prea puține apăsări pe ritm. Mai încearcă o dată.")?;
    Ok(CalibrationResult {
        latency_ms: e.latency_ms,
        spread_ms: e.spread_ms,
        taps_used: e.taps_used,
    })
}

/// Plăcile de sunet disponibile (pentru lista din setări).
#[tauri::command]
pub async fn list_output_devices() -> Vec<String> {
    natrix_audio::output_devices()
}

/// Placa aleasă (`None` = cea implicită a sistemului).
#[tauri::command]
pub fn get_output_device(state: State<'_, AppState>) -> Option<String> {
    state.net.settings.lock().unwrap().output_device.clone()
}

/// Schimbă placa de sunet: se salvează și se aplică imediat (redarea continuă
/// de la aceeași poziție pe noua ieșire).
#[tauri::command]
pub fn set_output_device(state: State<'_, AppState>, name: Option<String>) -> CmdResult<()> {
    {
        let mut s = state.net.settings.lock().unwrap();
        s.output_device = name.clone();
        s.save(&state.net.settings_path)
            .map_err(|e| format!("nu pot salva setarea: {e}"))?;
    }
    state.audio.send(Command::SetOutputDevice(name));
    Ok(())
}
