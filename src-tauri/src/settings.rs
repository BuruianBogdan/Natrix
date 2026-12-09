//! Setările locale ale aplicației, într-un fișier JSON în folderul de date:
//! numele afișat, token-ul anonim al dispozitivului și adresa serverului.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Adresa implicită a serverului (cel pornit local cu `cargo run -p natrix-server`).
pub const DEFAULT_SERVER_URL: &str = "ws://localhost:8080/ws";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Numele afișat celorlalți; `None` = încă necerut (prima pornire).
    pub display_name: Option<String>,
    /// Secretul anonim primit de la server. Nu pleacă nicăieri în afară de server.
    pub device_token: Option<String>,
    /// Adresa WebSocket a serverului.
    pub server_url: String,
    /// Întârzierea ieșirii audio a acestui dispozitiv (ms), ex. ~200 pentru
    /// căști Bluetooth. Redarea sincronizată compensează cu atât.
    pub output_latency_ms: i64,
    /// Placa de sunet aleasă (după nume); `None` = cea implicită a sistemului.
    pub output_device: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            display_name: None,
            device_token: None,
            server_url: DEFAULT_SERVER_URL.into(),
            output_latency_ms: 0,
            output_device: None,
        }
    }
}

impl Settings {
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
