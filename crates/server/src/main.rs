//! Serverul Canario – deocamdată gol.
//!
//! În Faza 2 devine un server axum: un task-actor per cameră, WebSocket,
//! coduri de invitație (vezi docs/PLAN.md).

#[tokio::main]
async fn main() {
    // `RUST_LOG=debug cargo run -p canario-server` pentru mai multe detalii.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    tracing::info!("canario-server pornit (schelet Faza 0). Ctrl+C pentru oprire.");
    tokio::signal::ctrl_c()
        .await
        .expect("nu pot asculta Ctrl+C");
    tracing::info!("oprit.");
}
