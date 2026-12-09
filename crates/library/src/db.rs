//! Stocarea bibliotecii în SQLite.
//!
//! O conexiune `rusqlite::Connection` nu poate fi folosită din mai multe fire
//! simultan. Soluția simplă: fiecare fir își deschide propria `Library` pe
//! același fișier. Modul WAL permite citiri în timp ce alt fir scrie, deci
//! interfața poate citi biblioteca în timpul unei scanări.

use crate::scan::{find_audio_files, hash_audio, read_tags};
use crate::{LibraryError, LibraryTrack, Result, ScanReport};
use natrix_core::{Track, TrackId};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

/// Schema bazei de date. `user_version` (un întreg din antetul SQLite)
/// ne spune ce versiune de schemă are fișierul; la schimbări viitoare
/// adăugăm pași noi de migrare.
const SCHEMA_V1: &str = "
CREATE TABLE IF NOT EXISTS folders (
    id       INTEGER PRIMARY KEY,
    path     TEXT NOT NULL UNIQUE,
    added_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS tracks (
    path        TEXT PRIMARY KEY,          -- un fișier = un rând
    folder_id   INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    track_id    TEXT NOT NULL,             -- BLAKE3 pe audio decodat (hex)
    title       TEXT NOT NULL,
    artist      TEXT,
    album       TEXT,
    duration_ms INTEGER NOT NULL,
    cover       BLOB,                      -- imaginea copertei, dacă există
    file_size   INTEGER NOT NULL,          -- pentru a detecta modificări
    file_mtime  INTEGER NOT NULL           -- (ms de la epoch)
);

CREATE INDEX IF NOT EXISTS tracks_track_id ON tracks(track_id);
";

/// Coloanele pe care le citim pentru o piesă (fără `cover`, care e mare).
const TRACK_COLUMNS: &str = "track_id, title, artist, album, duration_ms, path, cover IS NOT NULL";

/// Accesul la biblioteca locală.
pub struct Library {
    conn: Connection,
}

impl Library {
    /// Deschide (sau creează) biblioteca din fișierul `db_path`.
    pub fn open(db_path: &Path) -> Result<Self> {
        if let Some(dir) = db_path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(db_path)?)
    }

    /// Bibliotecă în memorie (pentru teste).
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        // WAL: citiri și scrieri concurente; busy_timeout: dacă alt fir ține
        // baza blocată, așteptăm puțin în loc să dăm eroare imediat.
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(Duration::from_secs(5))?;

        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version < 1 {
            conn.execute_batch(SCHEMA_V1)?;
            conn.pragma_update(None, "user_version", 1)?;
        }
        Ok(Self { conn })
    }

    /// Adaugă un folder în bibliotecă (fără să-l scaneze). Întoarce ID-ul lui.
    pub fn add_folder(&self, folder: &Path) -> Result<i64> {
        if !folder.is_dir() {
            return Err(LibraryError::FolderNotFound(folder.to_owned()));
        }
        let path = folder.to_string_lossy();
        self.conn.execute(
            "INSERT OR IGNORE INTO folders (path, added_at) VALUES (?1, ?2)",
            params![path, now_ms()],
        )?;
        Ok(self
            .conn
            .query_row("SELECT id FROM folders WHERE path = ?1", [path], |r| {
                r.get(0)
            })?)
    }

    /// Folderele adăugate.
    pub fn folders(&self) -> Result<Vec<PathBuf>> {
        let mut stmt = self
            .conn
            .prepare("SELECT path FROM folders ORDER BY path")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows
            .collect::<std::result::Result<Vec<_>, _>>()?
            .into_iter()
            .map(PathBuf::from)
            .collect())
    }

    /// Scanează un folder (îl adaugă dacă e nou).
    ///
    /// Fișierele cu aceeași dimensiune și dată de modificare ca la ultima
    /// scanare NU mai sunt re-hash-uite (hash-ul înseamnă decodarea întregii
    /// piese, deci e operația scumpă). Fișierele dispărute sunt șterse.
    ///
    /// `progress(făcute, total)` e apelat după fiecare fișier – util pentru UI.
    pub fn scan_folder(
        &mut self,
        folder: &Path,
        mut progress: impl FnMut(usize, usize),
    ) -> Result<ScanReport> {
        let folder_id = self.add_folder(folder)?;
        let files = find_audio_files(folder);
        let total = files.len();
        let mut report = ScanReport::default();
        let mut seen: HashSet<String> = HashSet::with_capacity(total);

        for (i, file) in files.iter().enumerate() {
            let key = file.to_string_lossy().into_owned();
            seen.insert(key.clone());

            match self.index_file(folder_id, file, &key) {
                Ok(Indexed::Added) => report.added += 1,
                Ok(Indexed::Updated) => report.updated += 1,
                Ok(Indexed::Unchanged) => report.unchanged += 1,
                Err(e) => {
                    tracing::warn!("sar peste {}: {e}", file.display());
                    report.failed += 1;
                }
            }
            progress(i + 1, total);
        }

        // Ștergem piesele din acest folder care nu mai există pe disc.
        let existing: Vec<String> = {
            let mut stmt = self
                .conn
                .prepare("SELECT path FROM tracks WHERE folder_id = ?1")?;
            stmt.query_map([folder_id], |r| r.get(0))?
                .collect::<std::result::Result<_, _>>()?
        };
        let tx = self.conn.transaction()?;
        for path in existing.iter().filter(|p| !seen.contains(*p)) {
            tx.execute("DELETE FROM tracks WHERE path = ?1", [path])?;
            report.removed += 1;
        }
        tx.commit()?;

        Ok(report)
    }

    /// Re-scanează toate folderele.
    pub fn rescan_all(&mut self, mut progress: impl FnMut(usize, usize)) -> Result<ScanReport> {
        let mut total = ScanReport::default();
        for folder in self.folders()? {
            if !folder.is_dir() {
                tracing::warn!("folderul {} nu mai există, îl sar", folder.display());
                continue;
            }
            let r = self.scan_folder(&folder, &mut progress)?;
            total.added += r.added;
            total.updated += r.updated;
            total.unchanged += r.unchanged;
            total.removed += r.removed;
            total.failed += r.failed;
        }
        Ok(total)
    }

    /// Indexează un singur fișier, sărind hash-ul dacă nu s-a schimbat.
    fn index_file(&self, folder_id: i64, file: &Path, key: &str) -> Result<Indexed> {
        let meta = std::fs::metadata(file)?;
        let size = meta.len() as i64;
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis() as i64);

        let known: Option<(i64, i64)> = self
            .conn
            .query_row(
                "SELECT file_size, file_mtime FROM tracks WHERE path = ?1",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if known == Some((size, mtime)) {
            return Ok(Indexed::Unchanged);
        }

        let tags = read_tags(file)?;
        let id = hash_audio(file)?;
        // Fără titlu în tag-uri => numele fișierului fără extensie.
        let title = tags.title.unwrap_or_else(|| {
            file.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        });

        self.conn.execute(
            "INSERT INTO tracks
                (path, folder_id, track_id, title, artist, album, duration_ms, cover, file_size, file_mtime)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(path) DO UPDATE SET
                folder_id = excluded.folder_id, track_id = excluded.track_id,
                title = excluded.title, artist = excluded.artist, album = excluded.album,
                duration_ms = excluded.duration_ms, cover = excluded.cover,
                file_size = excluded.file_size, file_mtime = excluded.file_mtime",
            params![
                key,
                folder_id,
                id.to_hex(),
                title,
                tags.artist,
                tags.album,
                tags.duration.as_millis() as i64,
                tags.cover,
                size,
                mtime
            ],
        )?;
        Ok(if known.is_some() {
            Indexed::Updated
        } else {
            Indexed::Added
        })
    }

    /// Toate piesele, ordonate după artist, album, titlu.
    pub fn tracks(&self) -> Result<Vec<LibraryTrack>> {
        self.query_tracks(
            &format!(
                "SELECT {TRACK_COLUMNS} FROM tracks
                 ORDER BY artist IS NULL, artist COLLATE NOCASE, album COLLATE NOCASE, title COLLATE NOCASE"
            ),
            [],
        )
    }

    /// Caută în titlu, artist și album (fără să conteze majusculele).
    pub fn search(&self, query: &str) -> Result<Vec<LibraryTrack>> {
        let query = query.trim();
        if query.is_empty() {
            return self.tracks();
        }
        // Escapăm caracterele speciale ale lui LIKE (`%` și `_`).
        let pattern = format!(
            "%{}%",
            query
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        self.query_tracks(
            &format!(
                "SELECT {TRACK_COLUMNS} FROM tracks
                 WHERE title LIKE ?1 ESCAPE '\\' OR artist LIKE ?1 ESCAPE '\\' OR album LIKE ?1 ESCAPE '\\'
                 ORDER BY artist IS NULL, artist COLLATE NOCASE, album COLLATE NOCASE, title COLLATE NOCASE"
            ),
            [pattern],
        )
    }

    /// Piesa cu un anumit `TrackId` (prima găsită, dacă sunt duplicate).
    pub fn track(&self, id: &TrackId) -> Result<Option<LibraryTrack>> {
        Ok(self
            .query_tracks(
                &format!("SELECT {TRACK_COLUMNS} FROM tracks WHERE track_id = ?1 LIMIT 1"),
                [id.to_hex()],
            )?
            .into_iter()
            .next())
    }

    /// Caută la mine o piesă pe care o redă camera. Fișierele NU circulă
    /// între prieteni, așa că fiecare o caută în biblioteca proprie:
    ///
    /// 1. după hash (`TrackId`): aceeași piesă, aceleași eșantioane audio;
    /// 2. altfel după titlu + artist (fără majuscule și spații la capete) și
    ///    durată la ±2 s: aceeași piesă, dar altă codare (mp3 vs flac) sau
    ///    alt fișier sursă.
    pub fn find_match(
        &self,
        id: &TrackId,
        title: &str,
        artist: Option<&str>,
        duration_ms: u64,
    ) -> Result<Option<LibraryTrack>> {
        if let Some(t) = self.track(id)? {
            return Ok(Some(t));
        }
        const TOLERANCE_MS: i64 = 2_000;
        let found = self.query_tracks(
            &format!(
                "SELECT {TRACK_COLUMNS} FROM tracks
                 WHERE lower(trim(title)) = lower(trim(?1))
                   AND lower(trim(coalesce(artist, ''))) = lower(trim(?2))
                   AND abs(duration_ms - ?3) <= ?4
                 ORDER BY abs(duration_ms - ?3)
                 LIMIT 1"
            ),
            params![
                title,
                artist.unwrap_or(""),
                duration_ms as i64,
                TOLERANCE_MS
            ],
        )?;
        Ok(found.into_iter().next())
    }

    /// Imaginea copertei pentru o piesă.
    pub fn cover(&self, id: &TrackId) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn
            .query_row(
                "SELECT cover FROM tracks WHERE track_id = ?1 AND cover IS NOT NULL LIMIT 1",
                [id.to_hex()],
                |r| r.get(0),
            )
            .optional()?)
    }

    fn query_tracks(&self, sql: &str, params: impl rusqlite::Params) -> Result<Vec<LibraryTrack>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params, |r| {
            let hex: String = r.get(0)?;
            // Un hash invalid ar însemna o bază de date coruptă.
            let id = TrackId::from_hex(&hex).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, e.into())
            })?;
            Ok(LibraryTrack {
                track: Track {
                    id,
                    title: r.get(1)?,
                    artist: r.get(2)?,
                    album: r.get(3)?,
                    duration: Duration::from_millis(r.get::<_, i64>(4)? as u64),
                },
                path: PathBuf::from(r.get::<_, String>(5)?),
                has_cover: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
}

enum Indexed {
    Added,
    Updated,
    Unchanged,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
