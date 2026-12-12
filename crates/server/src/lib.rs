//! Serverul Natrix: camere cu cod de invitație, prin WebSocket.
//!
//! - `GET /ws`: conexiunea WebSocket a aplicației (vezi `ws.rs`).
//! - `GET /health`: stare simplă, pentru monitorizare.
//! - UDP `NATRIX_VOICE_PORT`: releul de voce (QUIC, vezi `voice.rs`).
//!
//! Partea de server e o bibliotecă (`lib.rs`) plus un `main.rs` mic, ca
//! testele de integrare să poată porni serverul pe un port aleator.

mod code;
mod config;
mod db;
mod registry;
mod room;
mod voice;
mod ws;

pub use code::generate_code;
pub use config::Config;

use axum::extract::{State, WebSocketUpgrade};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use registry::Registry;
use room::RoomTimings;
use std::error::Error;
use std::sync::Arc;
use std::time::Instant;
use tokio::net::TcpListener;

/// Starea comună a serverului, clonată ieftin în fiecare handler.
#[derive(Clone)]
pub struct AppState {
    db: db::Db,
    registry: Arc<Registry>,
    /// Momentul pornirii: originea ceasului monoton din `Pong.server_time_ms`.
    started: Instant,
}

impl AppState {
    pub async fn new(config: &Config) -> Result<Self, Box<dyn Error + Send + Sync>> {
        let db = db::Db::open(&config.database_url).await?;
        let started = Instant::now();
        let timings = RoomTimings {
            reconnect_grace: config.reconnect_grace,
            empty_ttl: config.empty_room_ttl,
            schedule_lead: config.schedule_lead,
            ready_timeout: config.ready_timeout,
            clock: started,
        };
        let voice = config
            .voice_addr
            .map(voice::VoiceRelay::start)
            .transpose()?;
        Ok(Self {
            registry: Registry::new(db.clone(), timings, voice),
            db,
            started,
        })
    }

    /// Ora curentă pe ceasul monoton al serverului (ms de la pornire),
    /// aceeași ca în `Pong` și în ancorele de redare.
    pub fn server_time_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Portul UDP al releului de voce, dacă e pornit.
    pub fn voice_port(&self) -> Option<u16> {
        self.registry.voice().map(|v| v.port())
    }

    /// Numărul de camere deschise.
    pub fn room_count(&self) -> usize {
        self.registry.len()
    }
}

/// Rutele serverului.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/ws", get(ws_upgrade))
        .route("/health", get(health))
        .with_state(state)
}

/// Rulează serverul pe un listener deja deschis (până la Ctrl+C sau abort).
pub async fn serve(listener: TcpListener, state: AppState) -> std::io::Result<()> {
    axum::serve(listener, router(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
}

async fn ws_upgrade(ws: WebSocketUpgrade, State(state): State<AppState>) -> impl IntoResponse {
    // Limităm dimensiunea mesajelor: protocolul nostru are mesaje mici.
    ws.max_message_size(64 * 1024)
        .on_upgrade(move |socket| ws::handle_socket(socket, state))
}

async fn health(State(state): State<AppState>) -> impl IntoResponse {
    Json(serde_json::json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "protocol_version": natrix_protocol::PROTOCOL_VERSION,
        "rooms": state.room_count(),
        "voice_port": state.voice_port(),
    }))
}
