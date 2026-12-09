//! Teste de integrare: pornim serverul real pe un port aleator și vorbim cu
//! el prin WebSocket, ca un client adevărat.

use futures_util::{SinkExt, StreamExt};
use natrix_protocol::{ClientMessage, ErrorCode, Member, PROTOCOL_VERSION, ServerMessage};
use natrix_server::{AppState, Config, router};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Cât așteptăm un mesaj înainte să declarăm testul picat.
const WAIT: Duration = Duration::from_secs(3);

/// Pornește un server cu bază în memorie și timpi scurți. Întoarce URL-ul `/ws`.
async fn start_server(grace: Duration, empty_ttl: Duration) -> String {
    let config = Config {
        database_url: "sqlite::memory:".into(),
        reconnect_grace: grace,
        empty_room_ttl: empty_ttl,
        ..Config::default()
    };
    let state = AppState::new(&config).await.unwrap();
    // Portul 0 = sistemul alege un port liber.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    format!("ws://{addr}/ws")
}

async fn default_server() -> String {
    start_server(Duration::from_secs(60), Duration::from_secs(300)).await
}

/// Un client de test, „de mână", peste WebSocket.
struct TestClient {
    ws: Ws,
    device_id: String,
    token: String,
}

impl TestClient {
    /// Conectare + Hello; `token` = None pentru un dispozitiv nou.
    async fn connect(url: &str, name: &str, token: Option<String>) -> Self {
        let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        send_raw(
            &mut ws,
            &ClientMessage::Hello {
                protocol_version: PROTOCOL_VERSION,
                device_token: token,
                name: name.into(),
            },
        )
        .await;
        match recv_raw(&mut ws).await {
            ServerMessage::Welcome {
                device_id,
                device_token,
            } => Self {
                ws,
                device_id,
                token: device_token,
            },
            other => panic!("aștept Welcome, am primit {other:?}"),
        }
    }

    async fn send(&mut self, msg: ClientMessage) {
        send_raw(&mut self.ws, &msg).await;
    }

    async fn recv(&mut self) -> ServerMessage {
        recv_raw(&mut self.ws).await
    }

    /// Creează o cameră și întoarce codul ei.
    async fn create_room(&mut self) -> String {
        self.send(ClientMessage::CreateRoom).await;
        match self.recv().await {
            ServerMessage::RoomJoined { code, .. } => code,
            other => panic!("aștept RoomJoined, am primit {other:?}"),
        }
    }

    /// Intră în cameră; întoarce lista de membri și host-ul.
    async fn join(&mut self, code: &str) -> (Vec<Member>, String) {
        self.send(ClientMessage::JoinRoom { code: code.into() })
            .await;
        match self.recv().await {
            ServerMessage::RoomJoined {
                members, host_id, ..
            } => (members, host_id),
            other => panic!("aștept RoomJoined, am primit {other:?}"),
        }
    }

    /// Verifică că nu vine niciun mesaj în următoarea perioadă.
    async fn expect_silence(&mut self, d: Duration) {
        if let Ok(Some(Ok(Message::Text(t)))) = tokio::time::timeout(d, self.ws.next()).await {
            panic!("nu așteptam niciun mesaj, am primit {t}");
        }
    }

    async fn expect_error(&mut self, expected: ErrorCode) {
        match self.recv().await {
            ServerMessage::Error { code, .. } => assert_eq!(code, expected),
            other => panic!("aștept eroarea {expected:?}, am primit {other:?}"),
        }
    }
}

async fn send_raw(ws: &mut Ws, msg: &ClientMessage) {
    ws.send(Message::Text(msg.to_json().into())).await.unwrap();
}

async fn recv_raw(ws: &mut Ws) -> ServerMessage {
    loop {
        match tokio::time::timeout(WAIT, ws.next()).await {
            Ok(Some(Ok(Message::Text(t)))) => return ServerMessage::from_json(&t).unwrap(),
            Ok(Some(Ok(_))) => continue,
            other => panic!("niciun mesaj de la server: {other:?}"),
        }
    }
}

fn ids(members: &[Member]) -> Vec<&str> {
    members.iter().map(|m| m.device_id.as_str()).collect()
}

// ------------------------------------------------------------------ teste

#[tokio::test]
async fn creare_si_intrare_cu_trei_clienti() {
    let url = default_server().await;
    let mut ana = TestClient::connect(&url, "Ana", None).await;
    let mut bob = TestClient::connect(&url, "Bob", None).await;
    let mut cip = TestClient::connect(&url, "Cip", None).await;

    let code = ana.create_room().await;
    assert_eq!(code.len(), 6);

    let (members, host) = bob.join(&code).await;
    assert_eq!(ids(&members), [&ana.device_id, &bob.device_id]);
    assert_eq!(host, ana.device_id, "creatorul e host");
    match ana.recv().await {
        ServerMessage::MemberJoined { member } => {
            assert_eq!(member.name, "Bob");
            assert!(member.connected);
        }
        other => panic!("{other:?}"),
    }

    // Codul se poate scrie și cu litere mici / cratimă.
    let lower = format!("{}-{}", &code[..3], &code[3..]).to_lowercase();
    let (members, _) = cip.join(&lower).await;
    assert_eq!(members.len(), 3);
    assert!(matches!(
        ana.recv().await,
        ServerMessage::MemberJoined { .. }
    ));
    assert!(matches!(
        bob.recv().await,
        ServerMessage::MemberJoined { .. }
    ));
}

#[tokio::test]
async fn iesire_si_transfer_de_host() {
    let url = default_server().await;
    let mut ana = TestClient::connect(&url, "Ana", None).await;
    let mut bob = TestClient::connect(&url, "Bob", None).await;
    let mut cip = TestClient::connect(&url, "Cip", None).await;
    let code = ana.create_room().await;
    bob.join(&code).await;
    ana.recv().await; // MemberJoined Bob
    cip.join(&code).await;
    ana.recv().await; // MemberJoined Cip
    bob.recv().await; // MemberJoined Cip

    // Host-ul pleacă: rolul trece la Bob (următorul intrat), camera rămâne.
    let bob_id = bob.device_id.clone();
    ana.send(ClientMessage::LeaveRoom).await;
    assert_eq!(ana.recv().await, ServerMessage::RoomLeft);
    for c in [&mut bob, &mut cip] {
        assert_eq!(
            c.recv().await,
            ServerMessage::MemberLeft {
                device_id: ana.device_id.clone()
            }
        );
        assert_eq!(
            c.recv().await,
            ServerMessage::HostChanged {
                host_id: bob_id.clone()
            }
        );
    }

    // Ana poate reveni, dar acum e ultima, nu host.
    let (members, host) = ana.join(&code).await;
    assert_eq!(host, bob.device_id);
    assert_eq!(members.last().unwrap().device_id, ana.device_id);

    // Un membru care nu e host pleacă: fără HostChanged.
    assert!(matches!(
        cip.recv().await,
        ServerMessage::MemberJoined { .. }
    )); // Ana
    cip.send(ClientMessage::LeaveRoom).await;
    assert_eq!(cip.recv().await, ServerMessage::RoomLeft);
    assert!(matches!(
        bob.recv().await,
        ServerMessage::MemberJoined { .. }
    )); // Ana
    assert!(matches!(bob.recv().await, ServerMessage::MemberLeft { .. })); // Cip
    bob.expect_silence(Duration::from_millis(200)).await;
}

#[tokio::test]
async fn reconectare_in_perioada_de_gratie() {
    let grace = Duration::from_millis(600);
    let url = start_server(grace, Duration::from_secs(300)).await;
    let mut ana = TestClient::connect(&url, "Ana", None).await;
    let bob = TestClient::connect(&url, "Bob", None).await;
    let code = ana.create_room().await;
    let mut bob = bob;
    bob.join(&code).await;
    ana.recv().await; // MemberJoined

    // Bob pierde conexiunea (ex. Wi-Fi căzut).
    let (bob_id, bob_token) = (bob.device_id.clone(), bob.token.clone());
    drop(bob);
    match ana.recv().await {
        ServerMessage::MemberUpdated { member } => {
            assert_eq!(member.device_id, bob_id);
            assert!(
                !member.connected,
                "Bob apare deconectat, dar rămâne în cameră"
            );
        }
        other => panic!("{other:?}"),
    }

    // Revine înainte de expirare, cu același token => același dispozitiv.
    let mut bob = TestClient::connect(&url, "Bob", Some(bob_token)).await;
    assert_eq!(bob.device_id, bob_id);
    let (members, host) = bob.join(&code).await;
    assert_eq!(members.len(), 2, "nu apare de două ori");
    assert!(members.iter().all(|m| m.connected));
    assert_eq!(host, ana.device_id);
    match ana.recv().await {
        ServerMessage::MemberUpdated { member } => assert!(member.connected),
        other => panic!("{other:?}"),
    }

    // Timer-ul vechi de grație expiră, dar nu mai are efect.
    ana.expect_silence(grace * 2).await;
}

#[tokio::test]
async fn scos_dupa_perioada_de_gratie_si_host_nou() {
    let grace = Duration::from_millis(300);
    let url = start_server(grace, Duration::from_secs(300)).await;
    let ana = TestClient::connect(&url, "Ana", None).await;
    let mut bob = TestClient::connect(&url, "Bob", None).await;
    let mut ana = ana;
    let code = ana.create_room().await;
    bob.join(&code).await;
    ana.recv().await;

    // Host-ul dispare și nu mai revine.
    let ana_id = ana.device_id.clone();
    drop(ana);
    assert!(matches!(
        bob.recv().await,
        ServerMessage::MemberUpdated { .. }
    ));
    assert_eq!(
        bob.recv().await,
        ServerMessage::MemberLeft { device_id: ana_id }
    );
    assert_eq!(
        bob.recv().await,
        ServerMessage::HostChanged {
            host_id: bob.device_id.clone()
        }
    );
}

#[tokio::test]
async fn coduri_invalide_si_camere_inexistente() {
    let url = default_server().await;
    let mut ana = TestClient::connect(&url, "Ana", None).await;

    for bad in ["", "ABC", "ABCDEFG", "ABCD0E", "ABCDOE", "AB!DEF"] {
        ana.send(ClientMessage::JoinRoom { code: bad.into() }).await;
        ana.expect_error(ErrorCode::InvalidCode).await;
    }
    ana.send(ClientMessage::JoinRoom {
        code: "ZZZZZZ".into(),
    })
    .await;
    ana.expect_error(ErrorCode::RoomNotFound).await;

    ana.send(ClientMessage::LeaveRoom).await;
    ana.expect_error(ErrorCode::NotInRoom).await;

    // Într-o cameră nu poți crea alta.
    ana.create_room().await;
    ana.send(ClientMessage::CreateRoom).await;
    ana.expect_error(ErrorCode::AlreadyInRoom).await;
}

#[tokio::test]
async fn camera_goala_se_sterge_dupa_ttl() {
    let ttl = Duration::from_millis(300);
    let url = start_server(Duration::from_secs(60), ttl).await;
    let mut ana = TestClient::connect(&url, "Ana", None).await;

    // În timpul TTL-ului, camera goală încă există.
    let code = ana.create_room().await;
    ana.send(ClientMessage::LeaveRoom).await;
    ana.recv().await;
    ana.join(&code).await;

    // După TTL, dispare.
    ana.send(ClientMessage::LeaveRoom).await;
    ana.recv().await;
    tokio::time::sleep(ttl * 3).await;
    ana.send(ClientMessage::JoinRoom { code }).await;
    ana.expect_error(ErrorCode::RoomNotFound).await;
}

#[tokio::test]
async fn versiune_incompatibila_e_refuzata() {
    let url = default_server().await;
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    send_raw(
        &mut ws,
        &ClientMessage::Hello {
            protocol_version: PROTOCOL_VERSION + 1,
            device_token: None,
            name: "Viitor".into(),
        },
    )
    .await;
    match recv_raw(&mut ws).await {
        ServerMessage::Error { code, .. } => assert_eq!(code, ErrorCode::IncompatibleVersion),
        other => panic!("{other:?}"),
    }
    // Apoi serverul închide conexiunea.
    let next = tokio::time::timeout(WAIT, ws.next()).await.unwrap();
    assert!(matches!(
        next,
        None | Some(Ok(Message::Close(_))) | Some(Err(_))
    ));
}

#[tokio::test]
async fn primul_mesaj_trebuie_sa_fie_hello_si_tokenul_valid() {
    let url = default_server().await;
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    send_raw(&mut ws, &ClientMessage::CreateRoom).await;
    match recv_raw(&mut ws).await {
        ServerMessage::Error { code, .. } => assert_eq!(code, ErrorCode::HelloRequired),
        other => panic!("{other:?}"),
    }

    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    send_raw(
        &mut ws,
        &ClientMessage::Hello {
            protocol_version: PROTOCOL_VERSION,
            device_token: Some("inventat".into()),
            name: "X".into(),
        },
    )
    .await;
    match recv_raw(&mut ws).await {
        ServerMessage::Error { code, .. } => assert_eq!(code, ErrorCode::InvalidToken),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn acelasi_token_aceeasi_identitate_si_ping() {
    let url = default_server().await;
    let mut a = TestClient::connect(&url, "Ana", None).await;
    let again = TestClient::connect(&url, "Ana nouă", Some(a.token.clone())).await;
    assert_eq!(again.device_id, a.device_id);
    assert_eq!(again.token, a.token);

    a.send(ClientMessage::Ping { client_time_ms: 42 }).await;
    let first = match a.recv().await {
        ServerMessage::Pong {
            client_time_ms,
            server_recv_ms,
            server_send_ms,
        } => {
            assert_eq!(client_time_ms, 42);
            assert!(server_send_ms >= server_recv_ms, "t2 ≥ t1");
            server_recv_ms
        }
        other => panic!("{other:?}"),
    };
    tokio::time::sleep(Duration::from_millis(30)).await;
    a.send(ClientMessage::Ping { client_time_ms: 43 }).await;
    match a.recv().await {
        ServerMessage::Pong { server_recv_ms, .. } => {
            assert!(server_recv_ms >= first + 30, "ceasul serverului avansează")
        }
        other => panic!("{other:?}"),
    }

    // Un mesaj stricat nu închide conexiunea.
    a.ws.send(Message::Text("{nu e json".into())).await.unwrap();
    a.expect_error(ErrorCode::BadMessage).await;
}

#[tokio::test]
async fn health() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let url = default_server().await;
    let addr = url.trim_start_matches("ws://").trim_end_matches("/ws");
    let mut tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
    tcp.write_all(b"GET /health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut body = String::new();
    tcp.read_to_string(&mut body).await.unwrap();
    assert!(body.starts_with("HTTP/1.1 200"));
    assert!(body.contains(r#""status":"ok""#));
}

#[tokio::test]
async fn room_joined_contine_ancora_de_redare() {
    let url = default_server().await;
    let mut ana = TestClient::connect(&url, "Ana", None).await;
    let mut bob = TestClient::connect(&url, "Bob", None).await;
    let code = ana.create_room().await;
    // Cine intră primește ancora camerei (deocamdată nu se redă nimic).
    bob.send(ClientMessage::JoinRoom { code }).await;
    match bob.recv().await {
        ServerMessage::RoomJoined { playback, .. } => assert_eq!(playback, None),
        other => panic!("{other:?}"),
    }
}
