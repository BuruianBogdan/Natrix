//! Teste de integrare pentru redarea comună: 3 clienți reali, conectați la
//! serverul real prin WebSocket.

use futures_util::{SinkExt, StreamExt};
use natrix_protocol::{
    ClientMessage, ErrorCode, PROTOCOL_VERSION, QueueItem, RoomPlayback, ServerMessage, TrackId,
    TrackInfo,
};
use natrix_server::{AppState, Config, router};
use natrix_sync::current_position;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

const WAIT: Duration = Duration::from_secs(3);
const LEAD_MS: u64 = 300;

async fn start(ready_timeout: Duration) -> (String, AppState) {
    let config = Config {
        database_url: "sqlite::memory:".into(),
        schedule_lead: Duration::from_millis(LEAD_MS),
        ready_timeout,
        ..Config::default()
    };
    let state = AppState::new(&config).await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let served = state.clone();
    tokio::spawn(async move { axum::serve(listener, router(served)).await.unwrap() });
    (format!("ws://{addr}/ws"), state)
}

struct Client {
    ws: Ws,
    id: String,
    /// Ultima versiune a stării camerei văzută de client.
    version: u64,
}

impl Client {
    async fn connect(url: &str, name: &str) -> Self {
        let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        let hello = ClientMessage::Hello {
            protocol_version: PROTOCOL_VERSION,
            device_token: None,
            name: name.into(),
        };
        ws.send(Message::Text(hello.to_json().into()))
            .await
            .unwrap();
        let mut c = Self {
            ws,
            id: String::new(),
            version: 0,
        };
        match c.recv().await {
            ServerMessage::Welcome { device_id, .. } => c.id = device_id,
            other => panic!("{other:?}"),
        }
        c
    }

    async fn send(&mut self, msg: ClientMessage) {
        self.ws
            .send(Message::Text(msg.to_json().into()))
            .await
            .unwrap();
    }

    /// Următorul mesaj; ține minte versiunea stării.
    async fn recv(&mut self) -> ServerMessage {
        loop {
            match tokio::time::timeout(WAIT, self.ws.next()).await {
                Ok(Some(Ok(Message::Text(t)))) => {
                    let msg = ServerMessage::from_json(&t).unwrap();
                    match &msg {
                        ServerMessage::RoomJoined { version, .. }
                        | ServerMessage::PlaybackUpdate { version, .. }
                        | ServerMessage::QueueUpdate { version, .. }
                        | ServerMessage::HostOnlyChanged { version, .. } => self.version = *version,
                        _ => {}
                    }
                    return msg;
                }
                Ok(Some(Ok(_))) => continue,
                other => panic!("niciun mesaj: {other:?}"),
            }
        }
    }

    /// Primul mesaj care se potrivește; restul (membri noi etc.) sunt sărite.
    async fn until<T>(&mut self, mut f: impl FnMut(&ServerMessage) -> Option<T>) -> T {
        loop {
            let m = self.recv().await;
            if let Some(v) = f(&m) {
                return v;
            }
        }
    }

    async fn playback(&mut self) -> Option<RoomPlayback> {
        self.until(|m| match m {
            ServerMessage::PlaybackUpdate { playback, .. } => Some(playback.clone()),
            _ => None,
        })
        .await
    }

    async fn queue(&mut self) -> Vec<QueueItem> {
        self.until(|m| match m {
            ServerMessage::QueueUpdate { queue, .. } => Some(queue.clone()),
            _ => None,
        })
        .await
    }

    async fn error(&mut self) -> ErrorCode {
        self.until(|m| match m {
            ServerMessage::Error { code, .. } => Some(*code),
            _ => None,
        })
        .await
    }

    async fn expect_silence(&mut self, d: Duration) {
        if let Ok(Some(Ok(Message::Text(t)))) = tokio::time::timeout(d, self.ws.next()).await {
            panic!("nu așteptam niciun mesaj, am primit {t}");
        }
    }
}

fn track(name: &str, duration_ms: u64) -> TrackInfo {
    TrackInfo {
        track_id: TrackId::from_content(name.as_bytes()),
        title: name.into(),
        artist: Some("Test".into()),
        duration_ms,
    }
}

/// Ana creează camera, Bob și Cip intră. Întoarce clienții „liniștiți"
/// (toate mesajele de intrare consumate).
async fn room_of_three(url: &str) -> (Client, Client, Client) {
    let (a, b, c, _) = room_of_three_with_code(url).await;
    (a, b, c)
}

async fn room_of_three_with_code(url: &str) -> (Client, Client, Client, String) {
    let mut ana = Client::connect(url, "Ana").await;
    let mut bob = Client::connect(url, "Bob").await;
    let mut cip = Client::connect(url, "Cip").await;
    ana.send(ClientMessage::CreateRoom).await;
    let code = ana
        .until(|m| match m {
            ServerMessage::RoomJoined { code, .. } => Some(code.clone()),
            _ => None,
        })
        .await;
    for c in [&mut bob, &mut cip] {
        c.send(ClientMessage::JoinRoom { code: code.clone() }).await;
        c.until(|m| matches!(m, ServerMessage::RoomJoined { .. }).then_some(()))
            .await;
    }
    // Ana vede 2 intrări, Bob una.
    ana.until(|m| matches!(m, ServerMessage::MemberJoined { .. }).then_some(()))
        .await;
    ana.until(|m| matches!(m, ServerMessage::MemberJoined { .. }).then_some(()))
        .await;
    bob.until(|m| matches!(m, ServerMessage::MemberJoined { .. }).then_some(()))
        .await;
    (ana, bob, cip, code)
}

/// Adaugă piese în coadă (de la Ana) și întoarce coada văzută de toți.
async fn add_tracks(clients: &mut [&mut Client], tracks: &[TrackInfo]) -> Vec<QueueItem> {
    let mut queue = vec![];
    for t in tracks {
        let v = clients[0].version;
        clients[0]
            .send(ClientMessage::AddToQueue {
                version: v,
                track: t.clone(),
                play_now: false,
            })
            .await;
        for c in clients.iter_mut() {
            queue = c.queue().await;
        }
    }
    queue
}

/// Pornește piesa și confirmă `Ready` de la toți; întoarce ancora de redare.
async fn play_all_ready(clients: &mut [&mut Client], item: &str) -> RoomPlayback {
    let v = clients[0].version;
    clients[0]
        .send(ClientMessage::RequestPlay {
            version: v,
            queue_item_id: Some(item.into()),
        })
        .await;
    for c in clients.iter_mut() {
        let p = c.playback().await.unwrap();
        assert!(p.waiting, "întâi starea Waiting");
    }
    for c in clients.iter_mut() {
        c.send(ClientMessage::Ready {
            queue_item_id: item.into(),
            found: true,
        })
        .await;
    }
    let mut anchors = vec![];
    for c in clients.iter_mut() {
        anchors.push(c.playback().await.unwrap());
    }
    assert!(
        anchors.windows(2).all(|w| w[0] == w[1]),
        "aceeași ancoră pentru toți"
    );
    anchors.remove(0)
}

// ------------------------------------------------------------------ teste

#[tokio::test]
async fn play_pauza_seek_skip_ajung_la_toti_cu_aceeasi_ancora() {
    let (url, state) = start(Duration::from_secs(5)).await;
    let (mut ana, mut bob, mut cip) = room_of_three(&url).await;
    let queue = add_tracks(
        &mut [&mut ana, &mut bob, &mut cip],
        &[track("Unu", 180_000), track("Doi", 200_000)],
    )
    .await;
    assert_eq!(queue.len(), 2);

    // PLAY: Waiting, toți Ready, apoi pornire programată la acum + 300 ms.
    let before = state.server_time_ms();
    let anchor = play_all_ready(&mut [&mut ana, &mut bob, &mut cip], &queue[0].id).await;
    assert!(!anchor.paused && !anchor.waiting);
    assert_eq!(anchor.position_ms, 0);
    assert_eq!(anchor.queue_item_id, queue[0].id);
    assert!(
        anchor.at_server_ms >= before + LEAD_MS
            && anchor.at_server_ms <= state.server_time_ms() + LEAD_MS,
        "pornirea e programată în viitor, la ~300 ms"
    );

    // PAUZĂ de la Bob: toți primesc aceeași ancoră, cu poziția corectă.
    tokio::time::sleep(Duration::from_millis(500)).await;
    bob.send(ClientMessage::RequestPause {
        version: bob.version,
    })
    .await;
    let paused = [
        ana.playback().await,
        bob.playback().await,
        cip.playback().await,
    ];
    assert!(paused.windows(2).all(|w| w[0] == w[1]));
    let p = paused[0].clone().unwrap();
    assert!(p.paused);
    // Pauza se execută la at_server_ms: poziția = cât a mers piesa până atunci.
    assert_eq!(p.position_ms, p.at_server_ms - anchor.at_server_ms);

    // RESUME de la Cip.
    cip.send(ClientMessage::RequestResume {
        version: cip.version,
    })
    .await;
    let resumed = [
        ana.playback().await,
        bob.playback().await,
        cip.playback().await,
    ];
    assert!(resumed.windows(2).all(|w| w[0] == w[1]));
    let r = resumed[0].clone().unwrap();
    assert!(!r.paused);
    assert_eq!(r.position_ms, p.position_ms, "continuă de unde a rămas");

    // SEEK de la Ana la 1:00.
    ana.send(ClientMessage::RequestSeek {
        version: ana.version,
        position_ms: 60_000,
    })
    .await;
    let seeked = [
        ana.playback().await,
        bob.playback().await,
        cip.playback().await,
    ];
    assert!(seeked.windows(2).all(|w| w[0] == w[1]));
    assert_eq!(seeked[0].as_ref().unwrap().position_ms, 60_000);

    // SKIP: piesa a doua intră în Waiting.
    bob.send(ClientMessage::RequestSkip {
        version: bob.version,
    })
    .await;
    for c in [&mut ana, &mut bob, &mut cip] {
        let p = c.playback().await.unwrap();
        assert_eq!(p.queue_item_id, queue[1].id);
        assert!(p.waiting);
    }
    assert!(ana.version == bob.version && bob.version == cip.version);
}

#[tokio::test]
async fn cererile_concurente_castiga_doar_una() {
    let (url, _state) = start(Duration::from_secs(5)).await;
    let (mut ana, mut bob, mut cip) = room_of_three(&url).await;
    let queue = add_tracks(
        &mut [&mut ana, &mut bob, &mut cip],
        &[track("Unu", 180_000)],
    )
    .await;
    play_all_ready(&mut [&mut ana, &mut bob, &mut cip], &queue[0].id).await;

    // Ana apasă „pauză" și Bob face seek în același timp, pe aceeași versiune.
    let v = ana.version;
    assert_eq!(v, bob.version);
    ana.send(ClientMessage::RequestPause { version: v }).await;
    bob.send(ClientMessage::RequestSeek {
        version: v,
        position_ms: 90_000,
    })
    .await;

    // Exact una e aplicată (prima ajunsă la actor); cealaltă primește StaleVersion.
    let winner = cip.playback().await.unwrap();
    assert_eq!(winner.version, v + 1);
    let (ana_seen, bob_seen) = (ana.playback().await.unwrap(), bob.playback().await.unwrap());
    assert_eq!(ana_seen, winner);
    assert_eq!(bob_seen, winner);
    let pause_won = winner.paused;
    let loser = if pause_won { &mut bob } else { &mut ana };
    assert_eq!(loser.error().await, ErrorCode::StaleVersion);
    // Nimeni nu mai primește altă ancoră: doar o schimbare a avut loc.
    cip.expect_silence(Duration::from_millis(300)).await;

    // Cel respins are deja starea nouă și poate reîncerca, cu succes.
    let v2 = loser.version;
    assert_eq!(v2, v + 1);
    loser
        .send(ClientMessage::RequestSeek {
            version: v2,
            position_ms: 10_000,
        })
        .await;
    assert_eq!(cip.playback().await.unwrap().position_ms, 10_000);
}

#[tokio::test]
async fn cine_intra_la_jumatatea_piesei_calculeaza_pozitia_corecta() {
    let (url, state) = start(Duration::from_secs(5)).await;
    let (mut ana, mut bob, mut cip, code) = room_of_three_with_code(&url).await;
    let queue = add_tracks(
        &mut [&mut ana, &mut bob, &mut cip],
        &[track("Unu", 180_000)],
    )
    .await;
    let anchor = play_all_ready(&mut [&mut ana, &mut bob, &mut cip], &queue[0].id).await;

    // Piesa merge ~1 s, apoi intră Dan.
    tokio::time::sleep(Duration::from_millis(LEAD_MS + 1_000)).await;
    let mut dan = Client::connect(&url, "Dan").await;
    dan.send(ClientMessage::JoinRoom { code }).await;
    let (playback, queue_seen) = dan
        .until(|m| match m {
            ServerMessage::RoomJoined {
                playback, queue, ..
            } => Some((playback.clone(), queue.clone())),
            _ => None,
        })
        .await;
    let playback = playback.expect("primește ancora");
    assert_eq!(
        playback, anchor,
        "aceeași ancoră ca ceilalți, nicio logică specială"
    );
    assert_eq!(queue_seen, queue);
    assert_eq!(dan.version, ana.version);

    // Din ancoră, Dan calculează exact unde e piesa acum.
    let now = state.server_time_ms();
    let expected = now - anchor.at_server_ms;
    let pos = current_position(&playback, now);
    assert_eq!(pos, expected);
    assert!((900..2_000).contains(&pos), "piesa e la ~1 s: {pos} ms");
}

#[tokio::test]
async fn waiting_porneste_fara_cei_care_nu_sunt_gata() {
    // Timeout scurt pentru test.
    let (url, _state) = start(Duration::from_millis(400)).await;
    let (mut ana, mut bob, mut cip) = room_of_three(&url).await;
    let queue = add_tracks(
        &mut [&mut ana, &mut bob, &mut cip],
        &[track("Unu", 180_000)],
    )
    .await;
    let item = queue[0].id.clone();

    ana.send(ClientMessage::RequestPlay {
        version: ana.version,
        queue_item_id: Some(item.clone()),
    })
    .await;
    for c in [&mut ana, &mut bob, &mut cip] {
        assert!(c.playback().await.unwrap().waiting);
    }
    // Ana are piesa, lui Bob îi lipsește, Cip nu răspunde deloc.
    ana.send(ClientMessage::Ready {
        queue_item_id: item.clone(),
        found: true,
    })
    .await;
    bob.send(ClientMessage::Ready {
        queue_item_id: item.clone(),
        found: false,
    })
    .await;
    let status = cip
        .until(|m| match m {
            ServerMessage::ReadyStatus { ready, missing, .. } if !missing.is_empty() => {
                Some((ready.clone(), missing.clone()))
            }
            _ => None,
        })
        .await;
    assert_eq!(status.0, [ana.id.clone()]);
    assert_eq!(status.1, [bob.id.clone()], "Bob e marcat că nu are piesa");

    // După timeout, piesa pornește pentru toți, chiar fără Cip.
    let p = cip.playback().await.unwrap();
    assert!(!p.waiting && !p.paused);
    assert_eq!(ana.playback().await.unwrap(), p);
}

#[tokio::test]
async fn toti_gata_porneste_imediat_fara_timeout() {
    let (url, _state) = start(Duration::from_secs(30)).await;
    let (mut ana, mut bob, mut cip) = room_of_three(&url).await;
    let queue = add_tracks(
        &mut [&mut ana, &mut bob, &mut cip],
        &[track("Unu", 180_000)],
    )
    .await;
    // Cu timeout de 30 s, testul ar expira dacă serverul n-ar porni imediat.
    let p = play_all_ready(&mut [&mut ana, &mut bob, &mut cip], &queue[0].id).await;
    assert!(!p.waiting);
}

#[tokio::test]
async fn doar_hostul_controleaza_cand_e_activat() {
    let (url, _state) = start(Duration::from_secs(5)).await;
    let (mut ana, mut bob, mut cip) = room_of_three(&url).await;

    // Doar host-ul poate schimba setarea.
    bob.send(ClientMessage::SetHostOnly {
        version: bob.version,
        host_only: true,
    })
    .await;
    assert_eq!(bob.error().await, ErrorCode::NotAllowed);

    ana.send(ClientMessage::SetHostOnly {
        version: ana.version,
        host_only: true,
    })
    .await;
    for c in [&mut ana, &mut bob, &mut cip] {
        c.until(|m| {
            matches!(
                m,
                ServerMessage::HostOnlyChanged {
                    host_only: true,
                    ..
                }
            )
            .then_some(())
        })
        .await;
    }

    // Bob poate adăuga în coadă...
    bob.send(ClientMessage::AddToQueue {
        version: bob.version,
        track: track("A lui Bob", 100_000),
        play_now: false,
    })
    .await;
    let queue = ana.queue().await;
    assert_eq!(queue[0].added_by, bob.id);
    bob.queue().await;
    cip.queue().await;

    // ...dar nu poate porni, opri sau reordona.
    bob.send(ClientMessage::RequestPlay {
        version: bob.version,
        queue_item_id: None,
    })
    .await;
    assert_eq!(bob.error().await, ErrorCode::NotAllowed);
    bob.send(ClientMessage::AddToQueue {
        version: bob.version,
        track: track("Acum!", 100_000),
        play_now: true,
    })
    .await;
    assert_eq!(bob.error().await, ErrorCode::NotAllowed);

    // Host-ul poate.
    ana.send(ClientMessage::RequestPlay {
        version: ana.version,
        queue_item_id: None,
    })
    .await;
    assert!(cip.playback().await.unwrap().waiting);
}

#[tokio::test]
async fn piesa_terminata_trece_singura_la_urmatoarea() {
    let (url, _state) = start(Duration::from_secs(5)).await;
    let (mut ana, mut bob, mut cip) = room_of_three(&url).await;
    // Piese foarte scurte, ca testul să fie rapid.
    let queue = add_tracks(
        &mut [&mut ana, &mut bob, &mut cip],
        &[track("Scurtă 1", 300), track("Scurtă 2", 300)],
    )
    .await;
    play_all_ready(&mut [&mut ana, &mut bob, &mut cip], &queue[0].id).await;

    // La final (300 ms de start programat + 300 ms de piesă) vine a doua.
    for c in [&mut ana, &mut bob, &mut cip] {
        let p = c.playback().await.unwrap();
        assert_eq!(p.queue_item_id, queue[1].id);
        assert!(p.waiting);
    }
    for c in [&mut ana, &mut bob, &mut cip] {
        c.send(ClientMessage::Ready {
            queue_item_id: queue[1].id.clone(),
            found: true,
        })
        .await;
    }
    for c in [&mut ana, &mut bob, &mut cip] {
        assert!(!c.playback().await.unwrap().waiting);
    }
    // Coada s-a terminat: redarea se oprește pentru toți.
    for c in [&mut ana, &mut bob, &mut cip] {
        assert_eq!(c.playback().await, None);
    }
}

#[tokio::test]
async fn stergere_si_reordonare_in_coada() {
    let (url, _state) = start(Duration::from_secs(5)).await;
    let (mut ana, mut bob, mut cip) = room_of_three(&url).await;
    let queue = add_tracks(
        &mut [&mut ana, &mut bob, &mut cip],
        &[
            track("A", 100_000),
            track("B", 100_000),
            track("C", 100_000),
        ],
    )
    .await;
    let ids: Vec<_> = queue.iter().map(|q| q.id.clone()).collect();

    // C devine prima.
    bob.send(ClientMessage::MoveInQueue {
        version: bob.version,
        queue_item_id: ids[2].clone(),
        to_index: 0,
    })
    .await;
    for c in [&mut ana, &mut bob, &mut cip] {
        let q: Vec<_> = c.queue().await.into_iter().map(|q| q.id).collect();
        assert_eq!(q, [ids[2].clone(), ids[0].clone(), ids[1].clone()]);
    }

    // Pornim A și o ștergem în timp ce se redă: trece la următoarea (B).
    play_all_ready(&mut [&mut ana, &mut bob, &mut cip], &ids[0]).await;
    cip.send(ClientMessage::RemoveFromQueue {
        version: cip.version,
        queue_item_id: ids[0].clone(),
    })
    .await;
    for c in [&mut ana, &mut bob, &mut cip] {
        assert_eq!(c.queue().await.len(), 2);
        let p = c.playback().await.unwrap();
        assert_eq!(p.queue_item_id, ids[1]);
        assert!(p.waiting);
    }

    // Un element inexistent dă eroare.
    ana.send(ClientMessage::RemoveFromQueue {
        version: ana.version,
        queue_item_id: "NUEXISTA".into(),
    })
    .await;
    assert_eq!(ana.error().await, ErrorCode::InvalidRequest);
}

#[tokio::test]
async fn cererile_cer_camera_si_versiunea_curenta() {
    let (url, _state) = start(Duration::from_secs(5)).await;
    let mut solo = Client::connect(&url, "Solo").await;
    solo.send(ClientMessage::RequestPause { version: 0 }).await;
    assert_eq!(solo.error().await, ErrorCode::NotInRoom);

    let (mut ana, _bob, _cip) = room_of_three(&url).await;
    ana.send(ClientMessage::RequestPause {
        version: ana.version + 7,
    })
    .await;
    assert_eq!(ana.error().await, ErrorCode::StaleVersion);
}
