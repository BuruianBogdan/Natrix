//! Scanarea fișierelor: găsire, citire tag-uri, hash audio.

use crate::{LibraryError, Result};
use canario_core::TrackId;
use lofty::prelude::*;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Extensiile suportate (comparate fără majuscule).
const AUDIO_EXTENSIONS: &[&str] = &["mp3", "flac", "ogg", "wav", "m4a"];

/// Raportul unei scanări: câte piese au fost adăugate, actualizate etc.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct ScanReport {
    /// Piese noi, hash-uite acum.
    pub added: usize,
    /// Piese existente, dar modificate pe disc (re-hash-uite).
    pub updated: usize,
    /// Piese neschimbate (dimensiune + mtime identice) – fără hash.
    pub unchanged: usize,
    /// Piese care au dispărut de pe disc și au fost scoase din bibliotecă.
    pub removed: usize,
    /// Fișiere care n-au putut fi citite (corupte, format nesuportat).
    pub failed: usize,
}

/// Verifică după extensie dacă un fișier e audio suportat.
pub fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTENSIONS.iter().any(|a| a.eq_ignore_ascii_case(e)))
}

/// Toate fișierele audio dintr-un folder, recursiv, sortate după cale.
pub(crate) fn find_audio_files(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = walkdir::WalkDir::new(folder)
        .follow_links(true)
        .into_iter()
        // Ignorăm intrările pe care nu le putem citi (permisiuni etc.).
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file() && is_audio_file(e.path()))
        .map(|e| e.into_path())
        .collect();
    files.sort();
    files
}

/// Metadatele citite dintr-un fișier.
#[derive(Debug, Clone, Default)]
pub(crate) struct FileTags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration: Duration,
    /// Octeții imaginii (jpeg/png) dacă fișierul are copertă.
    pub cover: Option<Vec<u8>>,
}

/// Citește tag-urile cu `lofty`. Lipsa tag-urilor nu e eroare (WAV-urile
/// rareori au), doar fișierele pe care lofty nu le poate deschide deloc.
pub(crate) fn read_tags(path: &Path) -> Result<FileTags> {
    let tagged = lofty::read_from_path(path).map_err(|source| LibraryError::Tags {
        path: path.to_owned(),
        source,
    })?;

    let mut tags = FileTags {
        duration: tagged.properties().duration(),
        ..Default::default()
    };

    // `primary_tag` = tag-ul „principal" al formatului (ID3v2 la mp3 etc.);
    // dacă lipsește, luăm primul găsit.
    if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
        tags.title = tag
            .title()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        tags.artist = tag
            .artist()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        tags.album = tag
            .album()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        tags.cover = tag.pictures().first().map(|p| p.data().to_vec());
    }
    Ok(tags)
}

/// Calculează `TrackId` pe audio DECODAT (eșantioanele PCM), nu pe octeții
/// fișierului.
///
/// De ce: dacă tu și un prieten aveți aceeași piesă, dar cu tag-uri sau
/// coperți diferite, fișierele diferă, însă sunetul e identic. Hash-ul pe
/// audio decodat dă același ID în ambele cazuri. (Encodări diferite – de ex.
/// mp3 vs flac – dau totuși hash-uri diferite; pentru ele vine AcoustID mai
/// târziu, vezi docs/PLAN.md.)
///
/// Includem și rata de eșantionare + numărul de canale în hash, ca două
/// fișiere cu aceleași eșantioane dar redate diferit să nu se confunde.
pub fn hash_audio(path: &Path) -> Result<TrackId> {
    use rodio::Source;

    let decode_err = |message: String| LibraryError::Decode {
        path: path.to_owned(),
        message,
    };

    let file = File::open(path)?;
    let decoder = rodio::Decoder::try_from(file).map_err(|e| decode_err(e.to_string()))?;

    let mut hasher = blake3::Hasher::new();
    hasher.update(&decoder.sample_rate().get().to_le_bytes());
    hasher.update(&decoder.channels().get().to_le_bytes());

    // Adunăm eșantioanele într-un buffer și le dăm hasher-ului pe bucăți –
    // mult mai rapid decât câte un `update` pentru fiecare eșantion.
    let mut buf: Vec<u8> = Vec::with_capacity(64 * 1024);
    for sample in decoder {
        buf.extend_from_slice(&sample.to_le_bytes());
        if buf.len() >= 64 * 1024 {
            hasher.update(&buf);
            buf.clear();
        }
    }
    hasher.update(&buf);

    Ok(TrackId::from_bytes(*hasher.finalize().as_bytes()))
}
