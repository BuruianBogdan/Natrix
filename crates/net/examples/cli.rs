//! Un „prieten" de test, în terminal: se conectează la server, creează o
//! cameră (sau intră în una) și afișează ce se întâmplă.
//!
//!     cargo run -p natrix-net --example cli -- Bob            # creează cameră
//!     cargo run -p natrix-net --example cli -- Bob K7MPQ2     # intră în cameră
//!
//! Serverul implicit e ws://localhost:8080/ws; altul cu NATRIX_SERVER_URL.

use natrix_net::{NetClient, NetConfig, NetEvent};
use natrix_protocol::ServerMessage;

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let name = args.next().unwrap_or_else(|| "Bob".into());
    let code = args.next();
    let url =
        std::env::var("NATRIX_SERVER_URL").unwrap_or_else(|_| "ws://localhost:8080/ws".into());

    let (client, mut events) = NetClient::connect(NetConfig {
        url,
        name: name.clone(),
        device_token: None,
    });
    let mut asked = false;

    while let Some(event) = events.recv().await {
        match event {
            NetEvent::Status { status } => {
                println!(
                    "[conexiune] {:?}, ping {:?} ms, offset ceas {} ms ±{} (stabil: {})",
                    status.state,
                    status.rtt_ms,
                    status.offset_ms.map_or("?".into(), |o| format!("{o:.1}")),
                    status
                        .offset_error_ms
                        .map_or("?".into(), |e| format!("{e:.1}")),
                    status.clock_synced,
                );
            }
            NetEvent::Identity { device_id, .. } => {
                println!("[identitate] eu sunt {name} ({device_id})");
                if !asked {
                    asked = true;
                    match &code {
                        Some(c) => client.join_room(c.clone()),
                        None => client.create_room(),
                    }
                }
            }
            NetEvent::Server { message } => match message {
                ServerMessage::RoomJoined {
                    code,
                    members,
                    host_id,
                    ..
                } => {
                    println!("[cameră] {code}, host {host_id}");
                    for m in members {
                        println!("   - {} ({})", m.name, m.device_id);
                    }
                }
                other => println!("[server] {other:?}"),
            },
        }
    }
}
