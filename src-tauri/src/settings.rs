//! Setările locale ale aplicației, într-un fișier JSON în folderul de date:
//! numele afișat, token-ul anonim al dispozitivului și adresa serverului.

use natrix_desktop::notice::NoticeSettings;
use natrix_desktop::overlay::OverlaySettings;
use natrix_desktop::shortcuts::Shortcuts;
use natrix_voice::VoiceMode;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Adresa implicită a serverului (cel pornit local cu `cargo run -p natrix-server`).
pub const DEFAULT_SERVER_URL: &str = "ws://localhost:8080/ws";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Numele afișat celorlalți; `None` = încă necerut (prima pornire).
    pub display_name: Option<String>,
    /// Pașii de la prima pornire: `Some(false)` = începuți, `Some(true)` =
    /// terminați, `None` = setări dinaintea lor (vezi `needs_setup`).
    pub onboarded: Option<bool>,
    /// Secretul anonim primit de la server. Nu pleacă nicăieri în afară de server.
    pub device_token: Option<String>,
    /// Adresa WebSocket a serverului.
    pub server_url: String,
    /// Întârzierea ieșirii audio a acestui dispozitiv (ms), ex. ~200 pentru
    /// căști Bluetooth. Redarea sincronizată compensează cu atât.
    pub output_latency_ms: i64,
    /// Placa de sunet aleasă (după nume); `None` = cea implicită a sistemului.
    pub output_device: Option<String>,
    /// Volumul muzicii (0–1).
    pub music_volume: f32,
    /// Setările vocii.
    pub voice: VoiceSettings,
    /// Tray, scurtături globale, overlay, notificări.
    pub desktop: DesktopSettings,
}

/// Cum se poartă Natrix când nu e în față.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopSettings {
    /// Închiderea ferestrei o ascunde în tray, în loc să oprească aplicația.
    pub close_to_tray: bool,
    /// Am explicat deja, o dată, că aplicația rămâne în tray.
    pub tray_hint_shown: bool,
    pub shortcuts: Shortcuts,
    pub overlay: OverlaySettings,
    pub notices: NoticeSettings,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            close_to_tray: true,
            tray_hint_shown: false,
            shortcuts: Shortcuts::default(),
            overlay: OverlaySettings::default(),
            notices: NoticeSettings::default(),
        }
    }
}

/// Cum vorbim în camere. Aceeași structură circulă și spre interfață.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceSettings {
    pub mode: VoiceMode,
    /// Pragul activării vocale (dB; 0 = maxim).
    pub threshold_db: f32,
    /// Tasta de push-to-talk (`KeyboardEvent.code` din browser).
    pub ptt_key: String,
    /// Microfonul ales (după nume); `None` = cel implicit al sistemului.
    pub input_device: Option<String>,
    /// Suprimarea zgomotului de fond (RNNoise).
    pub noise_suppression: bool,
    /// Anularea ecoului: doar pentru cine ascultă din boxe.
    pub echo_cancellation: bool,
    /// Nivelul microfonului reglat automat.
    pub agc: bool,
    /// Cu cât scade muzica atunci când vorbește cineva (dB; 0 = deloc).
    pub duck_db: f32,
    /// Volumul fiecărui prieten, după ID-ul dispozitivului (1 = normal).
    pub volumes: HashMap<String, f32>,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            mode: VoiceMode::Vad,
            threshold_db: natrix_voice::controls::DEFAULT_THRESHOLD_DB,
            ptt_key: "KeyV".into(),
            input_device: None,
            noise_suppression: false,
            echo_cancellation: false,
            agc: true,
            duck_db: natrix_audio::DEFAULT_DUCK_DB,
            volumes: HashMap::new(),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            display_name: None,
            onboarded: None,
            device_token: None,
            server_url: DEFAULT_SERVER_URL.into(),
            output_latency_ms: 0,
            output_device: None,
            music_volume: 0.8,
            voice: VoiceSettings::default(),
            desktop: DesktopSettings::default(),
        }
    }
}

impl Settings {
    /// Arătăm pașii de la prima pornire? Cine are deja un nume dintr-o versiune
    /// mai veche nu mai trece prin ei.
    pub fn needs_setup(&self) -> bool {
        match self.onboarded {
            Some(done) => !done,
            None => self.display_name.is_none(),
        }
    }

    /// Citește setările; dacă fișierul lipsește sau e stricat, pornim de la zero.
    pub fn load(path: &Path) -> Self {
        let mut s: Self = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        // `NATRIX_SERVER_URL` are prioritate (util la teste și la a doua instanță).
        if let Ok(url) = std::env::var("NATRIX_SERVER_URL")
            && !url.trim().is_empty()
        {
            s.server_url = url;
        }
        s
    }

    /// Salvează setările (scriere atomică: fișier temporar + redenumire).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let tmp: PathBuf = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, path)
    }
}
