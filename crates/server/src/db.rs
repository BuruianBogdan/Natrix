//! Persistența: doar dispozitive și istoricul camerelor (SQLite prin sqlx).
//! Starea live a camerelor (cine e conectat, cine e host) NU stă aici, ci în
//! memorie, în actorii camerelor.

use crate::code::{generate_device_id, generate_token};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub struct Db {
    pool: SqlitePool,
}

impl Db {
    /// Deschide baza (o creează dacă lipsește) și rulează migrările din
    /// `migrations/` (incluse în binar la compilare).
    pub async fn open(url: &str) -> Result<Self, sqlx::Error> {
        let options = SqliteConnectOptions::from_str(url)?
            .create_if_missing(true)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
            .foreign_keys(true);
        // O bază `:memory:` există doar într-o conexiune, deci folosim una singură.
        let max = if url.contains(":memory:") { 1 } else { 5 };
        let pool = SqlitePoolOptions::new()
            .max_connections(max)
            .connect_with(options)
            .await?;
        sqlx::migrate!("./migrations").run(&pool).await?;
        Ok(Self { pool })
    }

    /// Creează un dispozitiv nou. Întoarce `(device_id, token)`.
    pub async fn create_device(&self, name: &str) -> Result<(String, String), sqlx::Error> {
        let id = generate_device_id();
        let token = generate_token();
        let now = now_ms();
        sqlx::query(
            "INSERT INTO devices (id, token_hash, name, created_at, last_seen_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(hash_token(&token))
        .bind(name)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok((id, token))
    }

    /// Găsește dispozitivul după token și îi actualizează numele.
    /// Întoarce `device_id`, sau `None` dacă token-ul e necunoscut.
    pub async fn authenticate(
        &self,
        token: &str,
        name: &str,
    ) -> Result<Option<String>, sqlx::Error> {
        sqlx::query_scalar(
            "UPDATE devices SET name = ?, last_seen_at = ? WHERE token_hash = ? RETURNING id",
        )
        .bind(name)
        .bind(now_ms())
        .bind(hash_token(token))
        .fetch_optional(&self.pool)
        .await
    }

    /// Notează în istoric o cameră nouă. Întoarce ID-ul rândului.
    pub async fn room_created(&self, code: &str, created_by: &str) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar(
            "INSERT INTO rooms (code, created_by, created_at) VALUES (?, ?, ?) RETURNING id",
        )
        .bind(code)
        .bind(created_by)
        .bind(now_ms())
        .fetch_one(&self.pool)
        .await
    }

    /// Notează închiderea unei camere.
    pub async fn room_closed(&self, room_id: i64) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE rooms SET closed_at = ? WHERE id = ?")
            .bind(now_ms())
            .bind(room_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// Hash-ul unui token (nu stocăm token-ul în clar).
fn hash_token(token: &str) -> String {
    blake3::hash(token.as_bytes()).to_hex().to_string()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
