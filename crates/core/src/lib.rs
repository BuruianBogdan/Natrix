//! Tipurile de domeniu ale aplicației Canario.
//!
//! Crate-ul NU are voie să depindă de Tauri: îl folosesc și clientul,
//! și serverul.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::Duration;

/// Versiunea nucleului (luată din Cargo.toml la compilare).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Identificatorul unei piese, derivat din CONȚINUTUL audio (hash BLAKE3).
///
/// De ce hash și nu un ID din baza de date? Pentru că doi prieteni care au
/// aceeași piesă pe disc trebuie să ajungă la același ID fără să-și trimită
/// fișierul. Serverul transmite doar acest ID + poziția (vezi docs/PLAN.md).
///
/// Notă: în Faza 1 hash-ul se va calcula pe audio DECODAT, nu pe fișier,
/// ca tag-urile diferite să nu schimbe ID-ul.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct TrackId([u8; 32]);

impl TrackId {
    /// Calculează ID-ul din octeții conținutului.
    pub fn from_content(bytes: &[u8]) -> Self {
        Self(*blake3::hash(bytes).as_bytes())
    }

    /// Construiește ID-ul dintr-un hash deja calculat (de ex. hash pe audio
    /// decodat, calculat în `canario-library`).
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Octeții bruți ai hash-ului.
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Reprezentarea hex (64 de caractere), folosită în JSON și în baza de date.
    pub fn to_hex(&self) -> String {
        blake3::Hash::from_bytes(self.0).to_hex().to_string()
    }

    /// Parsează un ID din hex.
    pub fn from_hex(s: &str) -> Result<Self, CoreError> {
        blake3::Hash::from_hex(s)
            .map(|h| Self(*h.as_bytes()))
            .map_err(|_| CoreError::InvalidTrackId(s.to_owned()))
    }
}

impl fmt::Display for TrackId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

// Conversiile de mai jos permit serde să scrie TrackId ca string hex.
impl From<TrackId> for String {
    fn from(id: TrackId) -> Self {
        id.to_hex()
    }
}

impl TryFrom<String> for TrackId {
    type Error = CoreError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::from_hex(&s)
    }
}

/// Metadatele unei piese din bibliotecă.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// Durata, serializată în milisecunde (mai ușor de folosit în JS).
    #[serde(with = "duration_ms")]
    pub duration: Duration,
}

/// Erorile comune ale nucleului.
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("ID de piesă invalid: {0}")]
    InvalidTrackId(String),
    #[error("piesa nu a fost găsită: {0}")]
    TrackNotFound(TrackId),
    #[error("eroare de I/O: {0}")]
    Io(#[from] std::io::Error),
}

/// Ajutor serde: `Duration` <-> număr de milisecunde.
mod duration_ms {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::time::Duration;

    pub fn serialize<S: Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u64(d.as_millis() as u64)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
        Ok(Duration::from_millis(u64::deserialize(d)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acelasi_continut_da_acelasi_id() {
        let a = TrackId::from_content(b"aceeasi piesa");
        let b = TrackId::from_content(b"aceeasi piesa");
        let c = TrackId::from_content(b"alta piesa");
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn hex_dus_intors() {
        let id = TrackId::from_content(b"test");
        assert_eq!(id.to_hex().len(), 64);
        assert_eq!(TrackId::from_hex(&id.to_hex()).unwrap(), id);
        assert!(TrackId::from_hex("nu-e-hex").is_err());
    }
}
