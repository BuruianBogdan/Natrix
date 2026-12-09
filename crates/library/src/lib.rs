//! Biblioteca locală de muzică a aplicației Canario.
//!
//! Ce face:
//! - scanează recursiv folderele adăugate de utilizator (mp3, flac, ogg, wav, m4a);
//! - citește tag-urile cu `lofty` (titlu, artist, album, durată, copertă);
//! - calculează `TrackId` = BLAKE3 pe audio DECODAT (vezi [`hash_audio`]);
//! - salvează totul în SQLite (`rusqlite`), tabelele `folders` și `tracks`.
//!
//! Crate-ul nu depinde de Tauri. Folderul bazei de date îl primește din afară
//! (carcasa Tauri îi dă folderul de date al aplicației).

mod db;
mod scan;

pub use db::Library;
pub use scan::{ScanReport, hash_audio, is_audio_file};

use canario_core::Track;
use serde::Serialize;
use std::path::PathBuf;

/// O piesă din bibliotecă: metadatele comune (`Track`) + informații locale.
///
/// `#[serde(flatten)]` pune câmpurile lui `Track` direct în obiectul JSON,
/// deci în JS primești `{ id, title, artist, album, duration, path, has_cover }`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LibraryTrack {
    #[serde(flatten)]
    pub track: Track,
    /// Calea fișierului pe acest calculator (diferă de la prieten la prieten).
    pub path: PathBuf,
    /// Dacă fișierul are copertă salvată în baza de date.
    pub has_cover: bool,
}

/// Erorile bibliotecii.
#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("eroare SQLite: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("eroare de I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("nu pot citi tag-urile din {path}: {source}")]
    Tags {
        path: PathBuf,
        source: lofty::error::FileParseError,
    },
    #[error("nu pot decoda {path}: {message}")]
    Decode { path: PathBuf, message: String },
    #[error("folderul nu există: {0}")]
    FolderNotFound(PathBuf),
}

pub type Result<T> = std::result::Result<T, LibraryError>;
