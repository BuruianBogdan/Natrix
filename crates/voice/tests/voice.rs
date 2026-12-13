//! Vocea cap la cap, fără microfon și fără placă de sunet: server real (cu
//! releu QUIC), clienți reali (`NetClient` + `Voice`), microfoane simulate
//! care „vorbesc" fiecare pe altă notă și plăci de sunet false care
//! înregistrează ce s-ar auzi.

use natrix_audio::native::Capture as Recording;
use natrix_audio::{DeviceChoice, NativeOutput, VoiceBus};
use natrix_net::{NetClient, NetConfig, NetEvent};
use natrix_protocol::voice::{VOICE_RATE, VoicePacket};
use natrix_protocol::{ClientMessage, ErrorCode, ServerMessage};
use natrix_server::{AppState, Config, router};
use natrix_voice::transport::{self, Ticket};
use natrix_voice::{InputChoice, TestState, Voice, VoiceConfig, VoiceState};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, UdpSocket};

// ------------------------------------------------------------------ unelte

async fn server(voice: bool) -> SocketAddr {
    let config = Config {
        database_url: "sqlite::memory:".into(),
        voice_addr: voice.then(|| SocketAddr::from(([127, 0, 0, 1], 0))),
        ..Config::default()
    };
    let state = AppState::new(&config).await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    addr
}

type Log = Arc<Mutex<Vec<ServerMessage>>>;

struct Friend {
    net: Arc<NetClient>,
    voice: Arc<Voice>,
    log: Log,
    heard: Recording,
    /// Dacă e nenul, portul de voce din token e înlocuit (proxy cu pierderi).
    port: Arc<AtomicU16>,
    bus: VoiceBus,
    _output: NativeOutput,
}

impl Friend {
    fn new(addr: SocketAddr, name: &str, mic: impl Fn(u64) -> f32 + Send + Sync + 'static) -> Self {
        let url = format!("ws://{addr}/ws");
        let (net, mut events) = NetClient::connect(NetConfig {
            url: url.clone(),
            name: name.into(),
            device_token: None,
        });
        let net = Arc::new(net);
        let heard = Recording::default();
        let bus = VoiceBus::default();
        let output = NativeOutput::open_with_voice(
            DeviceChoice::Fake {
                rate: VOICE_RATE,
                latency: Duration::ZERO,
                period: Duration::from_millis(10),
                skew: 1.0,
                capture: Some(heard.clone()),
                unplugged: Arc::default(),
            },
            bus.clone(),
        )
        .unwrap();
        let mixer = bus.clone();
        let sender = Arc::clone(&net);
        let voice = Arc::new(Voice::spawn(VoiceConfig {
            bus,
            input: InputChoice::Fake(Arc::new(mic)),
            server_url: url,
            send: Box::new(move |m| sender.voice(m)),
            on_status: Box::new(|_| {}),
        }));
        let (log, port) = (Log::default(), Arc::new(AtomicU16::new(0)));
        let (v, l, p) = (Arc::clone(&voice), Arc::clone(&log), Arc::clone(&port));
        tokio::spawn(async move {
            while let Some(e) = events.recv().await {
                if let NetEvent::Server { mut message } = e {
                    if let ServerMessage::VoiceToken { port, .. } = &mut message
                        && p.load(Ordering::Relaxed) != 0
                    {
                        *port = p.load(Ordering::Relaxed);
                    }
                    v.on_server(&message);
                    l.lock().unwrap().push(message);
                }
            }
        });
        Self {
            net,
            voice,
            log,
            heard,
            port,
            bus: mixer,
            _output: output,
        }
    }

    fn saw(&self, f: impl Fn(&ServerMessage) -> bool) -> bool {
        self.log.lock().unwrap().iter().any(f)
    }

    /// Câte token-uri de voce a primit.
    fn tokens(&self) -> usize {
        let log = self.log.lock().unwrap();
        log.iter()
            .filter(|m| matches!(m, ServerMessage::VoiceToken { .. }))
            .count()
    }

    fn device_id(&self) -> String {
        self.net.status().device_id.unwrap()
    }

    fn connected(&self) -> bool {
        self.voice.status().state == VoiceState::Connected
    }

    /// Cât de tare se aude nota `freq` în ultimele 400 ms (amplitudine).
    fn hears(&self, freq: f32) -> f32 {
        let rec = self.heard.lock().unwrap();
        let mono: Vec<f32> = rec.iter().step_by(2).copied().collect();
        let tail = &mono[mono.len().saturating_sub(VOICE_RATE as usize * 2 / 5)..];
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, s) in tail.iter().enumerate() {
            let a = i as f32 / VOICE_RATE as f32 * freq * std::f32::consts::TAU;
            re += s * a.cos();
            im += s * a.sin();
        }
        2.0 * (re * re + im * im).sqrt() / tail.len().max(1) as f32
    }
}

/// O „voce" pe nota `freq`, cu 4 silabe pe secundă. (Un ton perfect constant
/// ar fi luat de Opus drept zgomot de fond și oprit de DTX.)
fn tone(freq: f32) -> impl Fn(u64) -> f32 {
    move |n| {
        let w = |f: f32| ((n % 48_000) as f32 / 48_000.0 * f * std::f32::consts::TAU).sin();
        w(freq) * 0.2 * (0.7 + 0.3 * w(4.0))
    }
}

async fn eventually(what: &str, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < deadline, "a expirat: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Toți într-o cameră nouă (fără voce încă).
async fn gather(friends: &[&Friend]) {
    friends[0].net.create_room();
    eventually("camera", || friends[0].net.status().room.is_some()).await;
    let code = friends[0].net.status().room.unwrap();
    for f in &friends[1..] {
        f.net.join_room(code.clone());
    }
    for f in friends {
        eventually("toți în cameră", || f.net.status().room.is_some()).await;
    }
}

async fn all_in_voice(friends: &[&Friend]) {
    for f in friends {
        // Actorul de voce află de cameră printr-un mesaj: așteptăm întâi asta.
        eventually("RoomJoined", || {
            f.saw(|m| matches!(m, ServerMessage::RoomJoined { .. }))
        })
        .await;
        f.voice.join();
    }
    for f in friends {
        eventually("conectat la voce", || f.connected()).await;
    }
}

// ------------------------------------------------------------------- teste

const ANA: f32 = 400.0;
const BOB: f32 = 700.0;
const CIP: f32 = 1_100.0;
const LOUD: f32 = 0.08;
const QUIET: f32 = 0.02;

#[tokio::test(flavor = "multi_thread")]
async fn trei_prieteni_se_aud_intre_ei_dar_nu_pe_ei_insisi() {
    let addr = server(true).await;
    let (ana, bob, cip) = (
        Friend::new(addr, "Ana", tone(ANA)),
        Friend::new(addr, "Bob", tone(BOB)),
        Friend::new(addr, "Cip", tone(CIP)),
    );
    gather(&[&ana, &bob, &cip]).await;
    all_in_voice(&[&ana, &bob, &cip]).await;

    for (me, others, own) in [
        (&ana, [BOB, CIP], ANA),
        (&bob, [ANA, CIP], BOB),
        (&cip, [ANA, BOB], CIP),
    ] {
        for f in others {
            eventually(&format!("se aude nota {f}"), || me.hears(f) > LOUD).await;
        }
        assert!(me.hears(own) < QUIET, "nu mă aud pe mine");
    }
    let ana_id = ana.device_id();
    eventually("Bob vede că Ana vorbește", || {
        bob.saw(|m| {
            matches!(m, ServerMessage::SpeakingChanged { device_id, speaking: true }
                if *device_id == ana_id)
        })
    })
    .await;

    // Ana își taie microfonul: ceilalți nu o mai aud și văd indicatorul.
    ana.voice.set_muted(true);
    eventually("Bob nu o mai aude pe Ana", || bob.hears(ANA) < QUIET).await;
    assert!(bob.hears(CIP) > LOUD, "pe Cip îl aude în continuare");
    eventually("Bob vede că Ana e pe mut", || {
        bob.saw(|m| {
            matches!(m, ServerMessage::MuteChanged { device_id, muted: true }
                if *device_id == ana_id)
        })
    })
    .await;
    assert!(ana.hears(BOB) > LOUD, "pe mut, Ana îi aude pe ceilalți");

    // Cip iese din voce, dar rămâne în cameră.
    cip.voice.leave();
    eventually("Cip nu se mai aude", || bob.hears(CIP) < QUIET).await;
    assert!(bob.saw(|m| matches!(m, ServerMessage::VoiceLeft { .. })));
    eventually("Cip nu mai aude nimic", || cip.hears(BOB) < QUIET).await;
    assert!(cip.net.status().room.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn camerele_sunt_izolate() {
    let addr = server(true).await;
    let (ana, bob) = (
        Friend::new(addr, "Ana", tone(ANA)),
        Friend::new(addr, "Bob", tone(BOB)),
    );
    gather(&[&ana]).await;
    gather(&[&bob]).await;
    all_in_voice(&[&ana, &bob]).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(bob.hears(ANA) < 0.001 && ana.hears(BOB) < 0.001);
    assert_eq!(bob.voice.stats().unwrap().voice_received, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn dupa_reconectare_vocea_revine_singura() {
    let addr = server(true).await;
    let (ana, bob) = (
        Friend::new(addr, "Ana", tone(ANA)),
        Friend::new(addr, "Bob", |_| 0.0),
    );
    gather(&[&ana, &bob]).await;
    all_in_voice(&[&ana, &bob]).await;
    eventually("Bob o aude pe Ana", || bob.hears(ANA) > LOUD).await;
    // Schimbarea numelui închide WebSocket-ul și se reconectează.
    ana.net.set_name("Ana-Maria");
    // Reintrarea e prea rapidă ca să se audă pauza, dar se vede din token-ul
    // nou. De acolo încolo ascultăm cu o înregistrare goală.
    eventually("al doilea token", || ana.tokens() == 2).await;
    eventually("reconectată la voce", || ana.connected()).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    bob.heard.lock().unwrap().clear();
    tokio::time::sleep(Duration::from_millis(500)).await;
    eventually("Bob o aude din nou", || bob.hears(ANA) > LOUD).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn serverul_fara_voce_spune_asta() {
    let addr = server(false).await;
    let ana = Friend::new(addr, "Ana", tone(ANA));
    gather(&[&ana]).await;
    eventually("RoomJoined", || {
        ana.saw(|m| matches!(m, ServerMessage::RoomJoined { .. }))
    })
    .await;
    ana.voice.join();
    eventually("eroarea", || ana.voice.status().error.is_some()).await;
    assert_eq!(ana.voice.status().state, VoiceState::Off);
    assert!(ana.saw(|m| matches!(
        m,
        ServerMessage::Error {
            code: ErrorCode::VoiceUnavailable,
            ..
        }
    )));
}

/// Intră în voce „de mână": întoarce biletul primit de la server.
async fn ticket(f: &Friend) -> Ticket {
    let before = f.tokens();
    f.net.voice(ClientMessage::VoiceJoin);
    eventually("token de voce", || f.tokens() > before).await;
    let log = f.log.lock().unwrap();
    log.iter()
        .rev()
        .find_map(|m| match m {
            ServerMessage::VoiceToken {
                token,
                port,
                fingerprint,
                ..
            } => Some(Ticket {
                host: "127.0.0.1".into(),
                port: *port,
                fingerprint: fingerprint.clone(),
                token: token.clone(),
            }),
            _ => None,
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn releul_verifica_token_ul_si_clientul_verifica_amprenta() {
    let addr = server(true).await;
    let (ana, bob) = (
        Friend::new(addr, "Ana", |_| 0.0),
        Friend::new(addr, "Bob", |_| 0.0),
    );
    gather(&[&ana, &bob]).await;
    let good = ticket(&ana).await;

    let forged = Ticket {
        token: "00".repeat(32),
        ..good.clone()
    };
    assert!(transport::connect(&forged).await.is_err(), "token inventat");
    let spoofed = Ticket {
        fingerprint: "00".repeat(32),
        ..good.clone()
    };
    let e = transport::connect(&spoofed).await.unwrap_err();
    assert!(e.contains("amprenta"), "{e}");

    let a = transport::connect(&good).await.expect("token bun");
    assert!(
        transport::connect(&good).await.is_err(),
        "un token se folosește o singură dată"
    );

    // Releul scrie el vorbitorul, orice ar pretinde clientul.
    let b = transport::connect(&ticket(&bob).await).await.unwrap();
    let packet = VoicePacket {
        speaker: 999,
        seq: 5,
        timestamp: 960,
        payload: b"salut",
    };
    a.send_datagram(packet.to_bytes().into()).unwrap();
    let got = tokio::time::timeout(Duration::from_secs(2), b.read_datagram())
        .await
        .expect("ajunge la Bob")
        .unwrap();
    let got = VoicePacket::parse(&got).unwrap();
    assert_ne!(got.speaker, 999);
    assert_eq!((got.seq, got.payload), (5, &b"salut"[..]));

    // Ieșirea din cameră închide și conexiunea de voce.
    ana.net.leave_room();
    tokio::time::timeout(Duration::from_secs(2), a.closed())
        .await
        .expect("releul a închis conexiunea");
}

#[tokio::test(flavor = "multi_thread")]
async fn volum_per_persoana_deafen_si_ducking() {
    let addr = server(true).await;
    let (ana, bob, cip) = (
        Friend::new(addr, "Ana", |_| 0.0),
        Friend::new(addr, "Bob", tone(BOB)),
        Friend::new(addr, "Cip", tone(CIP)),
    );
    gather(&[&ana, &bob, &cip]).await;
    // Volumul e salvat pe dispozitiv: se aplică și dacă îl punem înainte ca
    // prietenul să intre în voce.
    ana.voice
        .set_volumes([(bob.device_id(), 0.25)].into_iter().collect());
    all_in_voice(&[&ana, &bob, &cip]).await;
    eventually("se aud amândoi", || {
        ana.hears(CIP) > LOUD && ana.hears(BOB) > 0.01
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let (b, c) = (ana.hears(BOB), ana.hears(CIP));
    let ratio = b / c;
    assert!((0.15..0.4).contains(&ratio), "Bob {b:.3}, Cip {c:.3}");
    assert!(ana.bus.mix().speaking(), "muzica e dată mai încet");

    // Deafen: nu mai aude pe nimeni și apare pe mut; la revenire, ca înainte.
    ana.voice.set_deafened(true);
    eventually("deafen", || ana.hears(BOB) + ana.hears(CIP) < 0.002).await;
    eventually("ducking oprit", || !ana.bus.mix().speaking()).await;
    let id = ana.device_id();
    eventually("Bob vede că Ana nu ascultă", || {
        bob.saw(|m| {
            matches!(m, ServerMessage::MuteChanged { device_id, muted: true } if *device_id == id)
        })
    })
    .await;
    ana.voice.set_deafened(false);
    assert!(!ana.voice.status().muted && !ana.voice.controls().muted());
    eventually("aude din nou", || ana.hears(CIP) > LOUD).await;

    // Pornirea microfonului în timpul deafen-ului le anulează pe amândouă.
    ana.voice.set_muted(true);
    ana.voice.set_deafened(true);
    ana.voice.set_muted(false);
    let s = ana.voice.status();
    assert!(!s.muted && !s.deafened);
}

#[tokio::test(flavor = "multi_thread")]
async fn testul_de_microfon_se_aude_doar_local_chiar_si_pe_mut() {
    let addr = server(true).await;
    let (ana, bob) = (
        Friend::new(addr, "Ana", tone(ANA)),
        Friend::new(addr, "Bob", |_| 0.0),
    );
    // Întâi fără cameră și fără voce.
    ana.voice.start_test();
    eventually("înregistrează", || {
        ana.voice.status().test == TestState::Recording
    })
    .await;
    assert!(ana.hears(ANA) < QUIET, "în timpul înregistrării e liniște");
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    ana.voice.stop_test();
    eventually("se aude testul", || ana.hears(ANA) > LOUD).await;
    eventually("s-a terminat", || ana.voice.status().test == TestState::Off).await;

    // Apoi în voce, pe mut: prietenii nu trebuie să audă nimic.
    gather(&[&ana, &bob]).await;
    ana.voice.set_muted(true);
    all_in_voice(&[&ana, &bob]).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    ana.voice.start_test();
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    ana.voice.stop_test();
    eventually("se aude testul", || ana.hears(ANA) > LOUD).await;
    eventually("s-a terminat", || ana.voice.status().test == TestState::Off).await;
    assert_eq!(bob.voice.stats().unwrap().voice_received, 0);

    // După test, microfonul se întoarce la cameră.
    ana.voice.set_muted(false);
    eventually("Bob o aude pe Ana", || bob.hears(ANA) > LOUD).await;

    // Un test la mijlocul conversației: imediat după el, Bob o aude din nou.
    tokio::time::sleep(Duration::from_secs(2)).await;
    ana.voice.start_test();
    tokio::time::sleep(Duration::from_millis(600)).await;
    ana.voice.stop_test();
    eventually("testul s-a terminat", || {
        ana.voice.status().test == TestState::Off
    })
    .await;
    bob.heard.lock().unwrap().clear();
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(bob.hears(ANA) > LOUD, "se aude imediat după test");
    assert_eq!(bob.voice.stats().unwrap().voice_late, 0);
}

/// Doar UDP-ul cade (firewall, schimbare de Wi-Fi): WebSocket-ul rămâne.
#[tokio::test(flavor = "multi_thread")]
async fn vocea_revine_dupa_ce_cade_doar_reteaua_udp() {
    let addr = server(true).await;
    let (ana, bob) = (
        Friend::new(addr, "Ana", tone(ANA)),
        Friend::new(addr, "Bob", |_| 0.0),
    );
    gather(&[&ana, &bob]).await;
    all_in_voice(&[&ana]).await;
    let relay = relay_port(&ana);
    let cut = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let proxy = bad_network(([127, 0, 0, 1], relay).into(), 0.0, 0.0, cut.clone()).await;
    bob.port.store(proxy, Ordering::Relaxed);
    all_in_voice(&[&bob]).await;
    eventually("Bob o aude pe Ana", || bob.hears(ANA) > LOUD).await;

    cut.store(true, Ordering::Relaxed);
    let start = Instant::now();
    eventually("Bob observă căderea", || !bob.connected()).await;
    eprintln!(
        "cădere observată după {:.1} s",
        start.elapsed().as_secs_f64()
    );
    assert!(bob.voice.status().error.is_some(), "interfața spune de ce");
    cut.store(false, Ordering::Relaxed);
    let start = Instant::now();
    eventually("Bob e din nou în voce", || bob.connected()).await;
    eprintln!("revenire după {:.1} s", start.elapsed().as_secs_f64());
    bob.heard.lock().unwrap().clear();
    eventually("Bob o aude din nou", || bob.hears(ANA) > LOUD).await;
}

fn relay_port(f: &Friend) -> u16 {
    let log = f.log.lock().unwrap();
    log.iter()
        .find_map(|m| match m {
            ServerMessage::VoiceToken { port, .. } => Some(*port),
            _ => None,
        })
        .unwrap()
}

/// Proxy UDP care pierde `loss` din pachetele server → client și le întârzie
/// aleator cu până la `jitter_ms` (deci le și reordonează).
async fn bad_network(
    upstream: SocketAddr,
    loss: f64,
    jitter_ms: f64,
    cut: Arc<std::sync::atomic::AtomicBool>,
) -> u16 {
    let front = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let back = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    back.connect(upstream).await.unwrap();
    let port = front.local_addr().unwrap().port();
    let client: Arc<Mutex<Option<SocketAddr>>> = Arc::default();
    let seed = Arc::new(AtomicU64::new(0x9E37_79B9_7F4A_7C15));
    let unit = move || {
        let mut x = seed.load(Ordering::Relaxed);
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        seed.store(x, Ordering::Relaxed);
        (x >> 11) as f64 / (1u64 << 53) as f64
    };
    let (f, b, c, cut2) = (front.clone(), back.clone(), client.clone(), cut.clone());
    tokio::spawn(async move {
        let mut buf = [0u8; 2048];
        while let Ok((n, from)) = f.recv_from(&mut buf).await {
            *c.lock().unwrap() = Some(from);
            if !cut2.load(Ordering::Relaxed) {
                let _ = b.send(&buf[..n]).await;
            }
        }
    });
    tokio::spawn(async move {
        let mut buf = [0u8; 2048];
        while let Ok(n) = back.recv(&mut buf).await {
            let Some(to) = *client.lock().unwrap() else {
                continue;
            };
            // Pachetele mari sunt din handshake: le lăsăm să treacă.
            let voice = n < 300;
            if cut.load(Ordering::Relaxed) || (voice && unit() < loss) {
                continue;
            }
            let delay = if voice { unit() * jitter_ms } else { 0.0 };
            let (front, data) = (front.clone(), buf[..n].to_vec());
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs_f64(delay / 1_000.0)).await;
                let _ = front.send_to(&data, to).await;
            });
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread")]
async fn retea_cu_pierderi_si_jitter_vocea_ramane_continua() {
    let addr = server(true).await;
    let (ana, bob) = (
        Friend::new(addr, "Ana", tone(ANA)),
        Friend::new(addr, "Bob", |_| 0.0),
    );
    gather(&[&ana, &bob]).await;
    all_in_voice(&[&ana]).await;
    let relay = ana
        .log
        .lock()
        .unwrap()
        .iter()
        .find_map(|m| match m {
            ServerMessage::VoiceToken { port, .. } => Some(*port),
            _ => None,
        })
        .unwrap();
    let proxy = bad_network(([127, 0, 0, 1], relay).into(), 0.05, 40.0, Arc::default()).await;
    bob.port.store(proxy, Ordering::Relaxed);
    all_in_voice(&[&bob]).await;
    eventually("Bob o aude pe Ana", || bob.hears(ANA) > LOUD).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    bob.heard.lock().unwrap().clear();
    tokio::time::sleep(Duration::from_secs(5)).await;

    let s = bob.voice.stats().unwrap();
    let rec = bob.heard.lock().unwrap().clone();
    // Câte bucăți de 10 ms au rămas fără sunet.
    let chunks: Vec<f32> = rec
        .as_chunks::<960>()
        .0
        .iter()
        .map(|c| c.iter().fold(0.0f32, |m, x| m.max(x.abs())))
        .collect();
    let silent = chunks.iter().filter(|&&p| p < 0.02).count();
    eprintln!(
        "5% pierderi + jitter 40 ms: {silent}/{} bucăți de 10 ms mute; {s:?}",
        chunks.len()
    );
    assert!(s.voice_recovered > 0, "FEC-ul a lucrat");
    assert!(
        silent * 100 < chunks.len() * 4,
        "{silent} din {} bucăți mute",
        chunks.len()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn intarzierea_gura_ureche() {
    let addr = server(true).await;
    // Ana „bate din palme": 200 ms de sunet la fiecare secundă.
    let claps: Arc<Mutex<Vec<Instant>>> = Arc::default();
    let c = Arc::clone(&claps);
    let sound = tone(ANA);
    let ana = Friend::new(addr, "Ana", move |n| {
        let i = n % 48_000;
        if i == 0 {
            c.lock().unwrap().push(Instant::now());
        }
        if i < 9_600 { sound(n) } else { 0.0 }
    });
    let bob = Friend::new(addr, "Bob", |_| 0.0);
    gather(&[&ana, &bob]).await;
    all_in_voice(&[&ana, &bob]).await;

    let mut delays = vec![];
    let mut seen = 0;
    let (mut quiet_for, start) = (0usize, Instant::now());
    while delays.len() < 5 && start.elapsed() < Duration::from_secs(12) {
        tokio::time::sleep(Duration::from_millis(1)).await;
        let rec = bob.heard.lock().unwrap();
        for s in rec[seen..].iter().step_by(2) {
            if s.abs() > 0.05 {
                if quiet_for > 14_400 {
                    let heard = Instant::now();
                    let last = claps.lock().unwrap().last().copied();
                    delays.extend(last.map(|t| (heard - t).as_secs_f64() * 1_000.0));
                }
                quiet_for = 0;
            } else {
                quiet_for += 1;
            }
        }
        seen = rec.len();
    }
    assert!(delays.len() >= 4, "bătăi auzite: {delays:?}");
    delays.sort_by(f64::total_cmp);
    let median = delays[delays.len() / 2];
    eprintln!("întârziere microfon → mixer (fără plăci de sunet): {median:.0} ms, {delays:.0?}");
    assert!(median < 180.0, "{median:.0} ms");
}
