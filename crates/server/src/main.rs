//! Punctul de intrare al serverului. Configurarea vine din variabile de
//! mediu (vezi `config.rs`):
//!
//! ```text
//! NATRIX_PORT=8080 NATRIX_DATABASE=natrix-server.db RUST_LOG=debug cargo run -p natrix-server
//! ```

use natrix_server::{AppState, Config, serve};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,natrix_server=debug".into()),
        )
        .init();

    let config = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("configurare invalidă: {e}");
            std::process::exit(2);
        }
    };

    let state = match AppState::new(&config).await {
        Ok(s) => s,
        Err(e) => {
            eprintln!(
                "nu pot porni serverul (baza de date: {}): {e}",
                config.database_url
            );
            std::process::exit(1);
        }
    };

    let listener = match tokio::net::TcpListener::bind(config.addr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("nu pot asculta pe {}: {e}", config.addr);
            std::process::exit(1);
        }
    };
    tracing::info!(
        "natrix-server ascultă pe ws://{}/ws (baza: {})",
        config.addr,
        config.database_url
    );

    match state.voice_port() {
        Some(port) => tracing::info!("releul de voce ascultă pe UDP {port}"),
        None => tracing::info!("releul de voce e oprit (NATRIX_VOICE_PORT=0)"),
    }

    if let Err(e) = serve(listener, state).await {
        tracing::error!("serverul s-a oprit cu eroare: {e}");
    }
    tracing::info!("oprit.");
}
