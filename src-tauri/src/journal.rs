//! Jurnalul aplicației: în terminal și în `logs/`, în folderul de date.
//! Pleacă de pe calculator doar dacă utilizatorul îl exportă și îl trimite el.

use crate::AppState;
use crate::settings::Settings;
use natrix_desktop::journal::{KEEP, MAX_BYTES, RollingFile, read_all, redact};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, fmt};

/// Pornește jurnalul. `RUST_LOG=debug npm run tauri dev` pentru mai multe detalii.
pub fn init(data_dir: &Path) -> PathBuf {
    let dir = data_dir.join("logs");
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,natrix=debug"));
    // Fără fișier (disc plin, permisiuni) aplicația merge mai departe.
    let file = RollingFile::open(&dir, MAX_BYTES, KEEP)
        .inspect_err(|e| eprintln!("nu pot scrie jurnalul: {e}"))
        .ok()
        .map(|f| fmt::layer().with_ansi(false).with_writer(Mutex::new(f)));
    tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer())
        .with(file)
        .init();

    // Un panic închide aplicația; măcar rămâne scris de ce.
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("{info}");
        default(info);
    }));
    tracing::info!("Natrix {} pe {}", env!("CARGO_PKG_VERSION"), os_info::get());
    dir
}

#[tauri::command]
pub fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Salvează raportul unde alege utilizatorul. Întoarce calea, sau `None` dacă
/// s-a răzgândit.
#[tauri::command]
pub async fn export_report(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let report = report(&app, &state);
    let picked = app
        .dialog()
        .file()
        .set_title("Salvează jurnalul Natrix")
        .set_file_name("natrix-jurnal.txt")
        .add_filter("Text", &["txt"])
        .blocking_save_file();
    let Some(path) = picked.and_then(|p| p.into_path().ok()) else {
        return Ok(None);
    };
    std::fs::write(&path, report).map_err(|e| format!("Nu pot salva jurnalul: {e}"))?;
    Ok(Some(path.display().to_string()))
}

fn report(app: &AppHandle, state: &AppState) -> String {
    let mut out = String::new();
    let connection = state
        .net
        .client
        .lock()
        .unwrap()
        .as_ref()
        .map(|c| c.status());
    let _ = writeln!(out, "Natrix {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(out, "Sistem: {}", os_info::get());
    if let Some(c) = connection {
        let _ = writeln!(
            out,
            "Conexiune: {:?}, RTT {:?} ms, ultima eroare: {:?}",
            c.state, c.rtt_ms, c.last_error
        );
    }
    let voice = state.net.voice.status();
    let _ = writeln!(
        out,
        "Voce: {:?}, eroare: {:?}, microfon: {:?}",
        voice.state, voice.error, voice.mic_error
    );
    let settings = public_settings(&state.net.settings.lock().unwrap());
    let _ = writeln!(out, "Setări: {settings}\n\n--- jurnal ---");
    out.push_str(&read_all(&state.logs));
    let home = app.path().home_dir().ok();
    redact(&out, home.as_deref().and_then(Path::to_str))
}

/// Setările, fără nume, token și ID-urile prietenilor.
fn public_settings(s: &Settings) -> String {
    let mut s = s.clone();
    s.display_name = None;
    s.device_token = None;
    s.voice.volumes.clear();
    serde_json::to_string_pretty(&s).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raportul_nu_contine_numele_si_tokenul() {
        let mut s = Settings {
            display_name: Some("Ana".into()),
            device_token: Some("secret".into()),
            ..Default::default()
        };
        s.voice.volumes.insert("PRIETEN".into(), 0.5);
        let text = public_settings(&s);
        for hidden in ["Ana", "secret", "PRIETEN"] {
            assert!(!text.contains(hidden), "{hidden}");
        }
        assert!(text.contains("server_url"));
    }
}
