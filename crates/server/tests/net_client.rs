//! Teste pentru `natrix-net` (clientul folosit de aplicație) contra serverului real.

use natrix_net::{ConnectionState, NetClient, NetConfig, NetEvent};
use natrix_protocol::{ErrorCode, ServerMessage};
use natrix_server::{AppState, Config, router};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::mpsc::UnboundedReceiver;

async fn start_server() -> (String, tokio::task::JoinHandle<()>) {
    let (url, task, _) = start_server_with_state().await;
    (url, task)
}

async fn start_server_with_state() -> (String, tokio::task::JoinHandle<()>, AppState) {
    let config = Config {
        database_url: "sqlite::memory:".into(),
        ..Config::default()
    };
    let state = AppState::new(&config).await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let served = state.clone();
    let task = tokio::spawn(async move { axum::serve(listener, router(served)).await.unwrap() });
    (format!("ws://{addr}/ws"), task, state)
}

fn client(url: &str, name: &str) -> (NetClient, UnboundedReceiver<NetEvent>) {
    NetClient::connect(NetConfig {
        url: url.into(),
        name: name.into(),
        device_token: None,
    })
}

/// Așteaptă primul mesaj de server care se potrivește.
async fn wait_server<T>(
    rx: &mut UnboundedReceiver<NetEvent>,
    mut f: impl FnMut(&ServerMessage) -> Option<T>,
) -> T {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(NetEvent::Server { message }) = rx.recv().await
                && let Some(v) = f(&message)
            {
                return v;
            }
        }
    })
    .await
    .expect("mesajul așteptat n-a venit")
}

#[tokio::test]
async fn doi_clienti_se_vad_in_camera_si_masoara_rtt() {
    let (url, _server) = start_server().await;
    let (ana, mut ana_rx) = client(&url, "Ana");
    let (bob, mut bob_rx) = client(&url, "Bob");

    ana.create_room();
    let code = wait_server(&mut ana_rx, |m| match m {
        ServerMessage::RoomJoined { code, .. } => Some(code.clone()),
        _ => None,
    })
    .await;

    bob.join_room(&code);
    let names = wait_server(&mut bob_rx, |m| match m {
        ServerMessage::RoomJoined { members, .. } => {
            Some(members.iter().map(|m| m.name.clone()).collect::<Vec<_>>())
        }
        _ => None,
    })
    .await;
    assert_eq!(names, ["Ana", "Bob"]);
    wait_server(&mut ana_rx, |m| {
        matches!(m, ServerMessage::MemberJoined { .. }).then_some(())
    })
    .await;

    // Primul Ping pleacă imediat; RTT-ul apare în stare.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let status = ana.status();
    assert_eq!(status.state, ConnectionState::Connected);
    assert_eq!(status.room.as_deref(), Some(code.as_str()));
    assert!(status.rtt_ms.is_some(), "RTT măsurat");
    assert!(status.device_id.is_some());
}

#[tokio::test]
async fn intrarea_in_alta_camera_iese_din_cea_veche() {
    let (url, _server) = start_server().await;
    let (ana, mut ana_rx) = client(&url, "Ana");
    let (bob, mut bob_rx) = client(&url, "Bob");
    let joined = |m: &ServerMessage| match m {
        ServerMessage::RoomJoined { code, .. } => Some(code.clone()),
        _ => None,
    };
    ana.create_room();
    bob.create_room();
    let first = wait_server(&mut ana_rx, joined).await;
    let second = wait_server(&mut bob_rx, joined).await;

    // Ca un link `natrix://join/…` deschis cât ești deja într-o cameră.
    ana.join_room(&second);
    assert_eq!(wait_server(&mut ana_rx, joined).await, second);
    assert_eq!(ana.status().room, Some(second));
    assert_ne!(ana.status().room, Some(first));
}

#[tokio::test]
async fn eroare_pentru_cod_inexistent() {
    let (url, _server) = start_server().await;
    let (c, mut rx) = client(&url, "Ana");
    c.join_room("ZZZZZZ");
    let code = wait_server(&mut rx, |m| match m {
        ServerMessage::Error { code, .. } => Some(*code),
        _ => None,
    })
    .await;
    assert_eq!(code, ErrorCode::RoomNotFound);
    assert_eq!(c.status().room, None);
}

/// Un proxy TCP minimal între client și server, pe care îl putem „tăia"
/// ca să simulăm o cădere de rețea (Wi-Fi pierdut).
struct Proxy {
    addr: std::net::SocketAddr,
    conns: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>>,
}

impl Proxy {
    async fn start(upstream: std::net::SocketAddr) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let conns: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            Default::default();
        let list = conns.clone();
        tokio::spawn(async move {
            loop {
                let (mut inbound, _) = listener.accept().await.unwrap();
                let task = tokio::spawn(async move {
                    if let Ok(mut outbound) = tokio::net::TcpStream::connect(upstream).await {
                        let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
                    }
                });
                list.lock().unwrap().push(task);
            }
        });
        Self { addr, conns }
    }

    /// Închide brusc toate conexiunile existente (noile conexiuni merg).
    fn cut(&self) {
        for task in self.conns.lock().unwrap().drain(..) {
            task.abort();
        }
    }
}

#[tokio::test]
async fn reconectare_automata_si_reintrare_in_camera() {
    let (server_url, _server) = start_server().await;
    let upstream = server_url
        .trim_start_matches("ws://")
        .trim_end_matches("/ws")
        .parse()
        .unwrap();
    let proxy = Proxy::start(upstream).await;

    // Bob e conectat direct; Ana trece prin proxy.
    let (bob, mut bob_rx) = client(&server_url, "Bob");
    bob.create_room();
    let code = wait_server(&mut bob_rx, |m| match m {
        ServerMessage::RoomJoined { code, .. } => Some(code.clone()),
        _ => None,
    })
    .await;

    let (ana, mut ana_rx) = client(&format!("ws://{}/ws", proxy.addr), "Ana");
    ana.join_room(&code);
    wait_server(&mut ana_rx, |m| {
        matches!(m, ServerMessage::RoomJoined { .. }).then_some(())
    })
    .await;
    let ana_id = ana.status().device_id.unwrap();
    wait_server(&mut bob_rx, |m| {
        matches!(m, ServerMessage::MemberJoined { .. }).then_some(())
    })
    .await;

    // Cădere de rețea pentru Ana.
    proxy.cut();

    // Bob o vede deconectată, dar încă în cameră...
    wait_server(&mut bob_rx, |m| match m {
        ServerMessage::MemberUpdated { member }
            if member.device_id == ana_id && !member.connected =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    // ...iar clientul Anei se reconectează și REINTRĂ SINGUR în cameră,
    // cu aceeași identitate (token salvat).
    let members = wait_server(&mut ana_rx, |m| match m {
        ServerMessage::RoomJoined { members, .. } => Some(members.clone()),
        _ => None,
    })
    .await;
    assert_eq!(members.len(), 2);
    wait_server(&mut bob_rx, |m| match m {
        ServerMessage::MemberUpdated { member }
            if member.device_id == ana_id && member.connected =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    assert_eq!(ana.status().state, ConnectionState::Connected);
    assert_eq!(ana.status().room.as_deref(), Some(code.as_str()));
    assert_eq!(ana.status().device_id.as_deref(), Some(ana_id.as_str()));
}

#[tokio::test]
async fn ceasul_clientului_se_sincronizeaza_cu_serverul() {
    let (url, _server, state) = start_server_with_state().await;
    // Pornim clientul puțin după server, ca ceasurile să difere clar.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (client, _rx) = client(&url, "Ana");

    // Ping la 1 s până la 5 eșantioane => stabil în ~4–5 s.
    tokio::time::timeout(Duration::from_secs(10), async {
        while !client.status().clock_synced {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("ceasul nu s-a stabilizat");

    let status = client.status();
    let offset = status.offset_ms.unwrap();
    assert!(
        offset >= 250.0,
        "serverul a pornit cu ~300 ms înainte: {offset}"
    );

    // Ora de server estimată de client = ora reală a serverului (localhost:
    // RTT sub 1 ms, deci eroarea vine doar din rotunjirea la ms).
    for _ in 0..5 {
        let estimated = client.server_now_ms().unwrap() as i64;
        let actual = state.server_time_ms() as i64;
        assert!(
            (estimated - actual).abs() <= 2,
            "estimat {estimated}, real {actual}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Și invers: ora de server de peste 500 ms corespunde unui moment local de peste ~500 ms.
    let target = state.server_time_ms() + 500;
    let when = client.local_instant_for(target).unwrap();
    let in_ms = when
        .saturating_duration_since(std::time::Instant::now())
        .as_millis() as i64;
    assert!((in_ms - 500).abs() <= 3, "peste {in_ms} ms");
}

#[tokio::test]
async fn cererile_de_redare_prin_client_poarta_versiunea_singure() {
    use natrix_net::RoomRequest;
    use natrix_protocol::{TrackId, TrackInfo};

    let (url, _server) = start_server().await;
    let (ana, mut ana_rx) = client(&url, "Ana");
    let (bob, mut bob_rx) = client(&url, "Bob");
    ana.create_room();
    let code = wait_server(&mut ana_rx, |m| match m {
        ServerMessage::RoomJoined { code, .. } => Some(code.clone()),
        _ => None,
    })
    .await;
    bob.join_room(&code);
    wait_server(&mut bob_rx, |m| {
        matches!(m, ServerMessage::RoomJoined { .. }).then_some(())
    })
    .await;

    // Aplicația nu știe nimic de versiuni: doar „adaugă și pornește".
    ana.room_request(RoomRequest::AddToQueue {
        track: TrackInfo {
            track_id: TrackId::from_content(b"x"),
            title: "X".into(),
            artist: None,
            duration_ms: 60_000,
        },
        play_now: true,
    });
    let item = wait_server(&mut bob_rx, |m| match m {
        ServerMessage::PlaybackUpdate {
            playback: Some(p), ..
        } if p.waiting => Some(p.queue_item_id.clone()),
        _ => None,
    })
    .await;
    for c in [&ana, &bob] {
        c.room_request(RoomRequest::Ready {
            queue_item_id: item.clone(),
            found: true,
        });
    }
    let started = |m: &ServerMessage| match m {
        ServerMessage::PlaybackUpdate {
            playback: Some(p), ..
        } if !p.waiting => Some(p.clone()),
        _ => None,
    };
    let a = wait_server(&mut ana_rx, started).await;
    let b = wait_server(&mut bob_rx, started).await;
    assert_eq!(a, b);

    // A doua cerere folosește automat noua versiune (altfel ar fi respinsă).
    bob.room_request(RoomRequest::Pause);
    let paused = wait_server(&mut ana_rx, |m| match m {
        ServerMessage::PlaybackUpdate {
            playback: Some(p), ..
        } if p.paused && !p.waiting => Some(p.clone()),
        _ => None,
    })
    .await;
    assert_eq!(paused.version, a.version + 1);
}
