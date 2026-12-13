//! Un „prieten" cu voce, fără interfață, ca să testezi vocea de unul singur
//! sau să măsori consumul:
//!
//! ```text
//! cargo run --release -p natrix-voice --example friend -- Bob [COD] [opțiuni]
//!   --fals       voce sintetică în loc de microfon
//!   --fara-sunet nu deschide placa de sunet (redă într-una simulată)
//! ```
//!
//! Fără COD creează o cameră și afișează codul. Serverul: `NATRIX_SERVER_URL`
//! sau `ws://localhost:8080/ws`.

use natrix_audio::{DeviceChoice, NativeOutput, VoiceBus};
use natrix_net::{NetClient, NetConfig, NetEvent};
use natrix_protocol::ServerMessage;
use natrix_voice::capture::fake_speech;
use natrix_voice::{InputChoice, Voice, VoiceConfig};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    tracing_subscriber::fmt().init();
    let (flags, args): (Vec<_>, Vec<_>) =
        std::env::args().skip(1).partition(|a| a.starts_with("--"));
    let has = |f: &str| flags.iter().any(|x| x == f);
    let name = args.first().cloned().unwrap_or_else(|| "Prieten".into());
    let url =
        std::env::var("NATRIX_SERVER_URL").unwrap_or_else(|_| "ws://localhost:8080/ws".into());

    let bus = VoiceBus::default();
    let device = if has("--fara-sunet") {
        DeviceChoice::fake(48_000)
    } else {
        DeviceChoice::System(None)
    };
    let _output = NativeOutput::open_with_voice(device, bus.clone()).expect("placa de sunet");

    let (net, mut events) = NetClient::connect(NetConfig {
        url: url.clone(),
        name,
        device_token: None,
    });
    let net = Arc::new(net);
    match args.get(1) {
        Some(code) => net.join_room(code.clone()),
        None => net.create_room(),
    }
    let sender = Arc::clone(&net);
    let voice = Voice::spawn(VoiceConfig {
        bus,
        input: if has("--fals") {
            InputChoice::Fake(fake_speech())
        } else {
            InputChoice::System(None)
        },
        server_url: url,
        send: Box::new(move |m| sender.voice(m)),
        on_status: Box::new(|s| println!("voce: {s:?}")),
    });

    let mut tick = tokio::time::interval(Duration::from_secs(10));
    let mut last = (Instant::now(), voice.stats().unwrap_or_default());
    loop {
        tokio::select! {
            e = events.recv() => match e {
                Some(NetEvent::Server { message }) => {
                    voice.on_server(&message);
                    match message {
                        ServerMessage::RoomJoined { code, .. } => {
                            println!("camera {code}");
                            voice.join();
                        }
                        ServerMessage::Error { message, .. } => println!("eroare: {message}"),
                        _ => {}
                    }
                }
                Some(_) => {}
                None => return,
            },
            _ = tick.tick() => {
                let Some(s) = voice.stats() else { continue };
                let secs = last.0.elapsed().as_secs_f64();
                // +28 de octeți pe datagramă: antetele IPv4 și UDP.
                let kbps = |b1: u64, b0: u64, d1: u64, d0: u64| {
                    (b1.saturating_sub(b0) + 28 * d1.saturating_sub(d0)) as f64 * 8.0 / 1_000.0 / secs
                };
                println!(
                    "trimis {:.1} kb/s, primit {:.1} kb/s | rezervă {:.0} ms, RTT {:.1} ms | \
                     primite {}, FEC {}, ascunse {}, târzii {}",
                    kbps(s.sent_bytes, last.1.sent_bytes, s.sent_datagrams, last.1.sent_datagrams),
                    kbps(s.received_bytes, last.1.received_bytes, s.received_datagrams, last.1.received_datagrams),
                    s.buffer_ms, s.rtt_ms,
                    s.voice_received, s.voice_recovered, s.voice_concealed, s.voice_late,
                );
                last = (Instant::now(), s);
            }
        }
    }
}
