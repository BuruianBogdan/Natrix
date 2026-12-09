//! Test complet al redării comune, fără interfață și fără placă de sunet:
//! server real + 3 participanți, fiecare cu biblioteca lui (fișiere WAV
//! reale), clientul de rețea real, coordonatorul `RoomPlayer` și un motor
//! audio cu ieșire simulată care notează CÂND pornește și se oprește.
//!
//! - Ana are piesa „la.wav".
//! - Bob are ACEEAȘI piesă, dar sub alt nume de fișier (potrivire după hash).
//! - Cip nu o are deloc.

use natrix_audio::{AudioEvent, Output};
use natrix_jam::{LocalStatus, PendingReady, RoomPlayer, on_prepared};
use natrix_library::Library;
use natrix_net::{NetClient, NetConfig, NetEvent, RoomRequest};
use natrix_protocol::TrackInfo;
use natrix_server::{AppState, Config, router};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::TcpListener;

// ------------------------------------------------- ieșire audio simulată

#[derive(Debug, Clone, PartialEq)]
enum Ev {
    Load { path: PathBuf, paused: bool },
    Resume { position: Duration },
    Pause { position: Duration },
    Stop,
}

#[derive(Default)]
struct FakeState {
    log: Vec<(Instant, Ev)>,
    base: Duration,
    playing_since: Option<Instant>,
}

impl FakeState {
    fn position(&self) -> Duration {
        self.base + self.playing_since.map_or(Duration::ZERO, |t| t.elapsed())
    }
}

#[derive(Clone, Default)]
struct FakeOutput(Arc<Mutex<FakeState>>);

impl Output for FakeOutput {
    fn load(&mut self, path: &Path, paused: bool) -> Result<Option<Duration>, String> {
        let mut s = self.0.lock().unwrap();
        s.base = Duration::ZERO;
        s.playing_since = (!paused).then(Instant::now);
        s.log.push((
            Instant::now(),
            Ev::Load {
                path: path.to_owned(),
                paused,
            },
        ));
        Ok(Some(Duration::from_secs(3)))
    }
    fn pause(&mut self) {
        let mut s = self.0.lock().unwrap();
        s.base = s.position();
        s.playing_since = None;
        let position = s.base;
        s.log.push((Instant::now(), Ev::Pause { position }));
    }
    fn resume(&mut self) {
        let mut s = self.0.lock().unwrap();
        if s.playing_since.is_none() {
            s.playing_since = Some(Instant::now());
        }
        let position = s.position();
        s.log.push((Instant::now(), Ev::Resume { position }));
    }
    fn stop(&mut self) {
        let mut s = self.0.lock().unwrap();
        s.playing_since = None;
        s.log.push((Instant::now(), Ev::Stop));
    }
    fn seek(&mut self, position: Duration) -> Result<(), String> {
        let mut s = self.0.lock().unwrap();
        s.base = position;
        if s.playing_since.is_some() {
            s.playing_since = Some(Instant::now());
        }
        Ok(())
    }
    fn set_volume(&mut self, _volume: f32) {}
    fn position(&self) -> Duration {
        self.0.lock().unwrap().position()
    }
    fn is_finished(&self) -> bool {
        false
    }
}

// ------------------------------------------------------- participanți

struct Participant {
    net: Arc<Mutex<Option<NetClient>>>,
    audio: FakeOutput,
    local: Arc<Mutex<Option<LocalStatus>>>,
    library: Library,
    _dir: tempfile::TempDir,
}

impl Participant {
    /// Pornește un participant cu biblioteca dată (nume fișier -> frecvență).
    async fn start(url: &str, name: &str, files: &[(&str, f32)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let music = dir.path().join("muzica");
        std::fs::create_dir(&music).unwrap();
        for (file, freq) in files {
            write_sine_wav(&music.join(file), *freq, 3_000);
        }
        let db_path = dir.path().join("library.db");
        let mut library = Library::open(&db_path).unwrap();
        library.scan_folder(&music, |_, _| {}).unwrap();

        // Motorul audio real, cu ieșire simulată.
        let audio = FakeOutput::default();
        let out = audio.clone();
        let (audio_handle, audio_events, _) = natrix_audio::spawn(move || Ok(out));

        let (client, mut net_events) = NetClient::connect(NetConfig {
            url: url.into(),
            name: name.into(),
            device_token: None,
        });
        let net = Arc::new(Mutex::new(Some(client)));
        let pending: Arc<Mutex<Option<PendingReady>>> = Arc::default();
        let local: Arc<Mutex<Option<LocalStatus>>> = Arc::default();

        // Ca în aplicație: evenimentele audio (Prepared -> Ready)...
        let (p, n) = (pending.clone(), net.clone());
        std::thread::spawn(move || {
            for e in audio_events {
                if let AudioEvent::Prepared { track_id } = e {
                    on_prepared(&track_id, &p, &n);
                }
            }
        });
        // ...și mesajele serverului către coordonator.
        let sink = local.clone();
        let mut player = RoomPlayer::new(
            audio_handle,
            db_path,
            net.clone(),
            Box::new(move |s| *sink.lock().unwrap() = Some(s)),
            pending,
        );
        tokio::spawn(async move {
            while let Some(e) = net_events.recv().await {
                match e {
                    NetEvent::Server { message } => player.on_server(&message),
                    NetEvent::Status { status } => player.on_status(&status),
                    NetEvent::Identity { .. } => {}
                }
            }
        });

        Self {
            net,
            audio,
            local,
            library,
            _dir: dir,
        }
    }

    fn client<R>(&self, f: impl FnOnce(&NetClient) -> R) -> R {
        f(self.net.lock().unwrap().as_ref().unwrap())
    }

    fn log(&self) -> Vec<(Instant, Ev)> {
        self.audio.0.lock().unwrap().log.clone()
    }

    /// Momentul primului eveniment care se potrivește.
    async fn wait_for(&self, f: impl Fn(&Ev) -> bool) -> (Instant, Ev) {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(e) = self.log().into_iter().find(|(_, e)| f(e)) {
                    return e;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("evenimentul audio n-a venit")
    }

    async fn wait_room(&self) -> String {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(code) = self.client(|c| c.status().room) {
                    return code;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("n-a intrat în cameră")
    }
}

/// WAV mono 16 biți cu o sinusoidă.
fn write_sine_wav(path: &Path, freq: f32, millis: u32) {
    let rate: u32 = 8_000;
    let n = rate * millis / 1000;
    let mut data = Vec::with_capacity(n as usize * 2);
    for i in 0..n {
        let s =
            ((i as f32 / rate as f32) * freq * std::f32::consts::TAU).sin() * 0.5 * i16::MAX as f32;
        data.extend_from_slice(&(s as i16).to_le_bytes());
    }
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
    wav.extend_from_slice(&data);
    std::fs::write(path, wav).unwrap();
}

async fn start_server() -> String {
    let config = Config {
        database_url: "sqlite::memory:".into(),
        schedule_lead: Duration::from_millis(300),
        ready_timeout: Duration::from_secs(3),
        ..Config::default()
    };
    let state = AppState::new(&config).await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    format!("ws://{addr}/ws")
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

// ------------------------------------------------------------------ testul

#[tokio::test(flavor = "multi_thread")]
async fn trei_participanti_pornesc_si_opresc_piesa_in_acelasi_moment() {
    let url = start_server().await;
    let ana = Participant::start(&url, "Ana", &[("la.wav", 440.0), ("do.wav", 523.0)]).await;
    let bob = Participant::start(&url, "Bob", &[("piesa-mea-preferata.wav", 440.0)]).await;
    let cip = Participant::start(&url, "Cip", &[("do.wav", 523.0)]).await;

    ana.client(|c| c.create_room());
    let code = ana.wait_room().await;
    bob.client(|c| c.join_room(&code));
    cip.client(|c| c.join_room(&code));
    bob.wait_room().await;
    cip.wait_room().await;

    // Ana adaugă „la" din biblioteca ei și o pornește.
    let la = ana.library.search("la").unwrap().remove(0);
    ana.client(|c| {
        c.room_request(RoomRequest::AddToQueue {
            track: TrackInfo {
                track_id: la.track.id,
                title: la.track.title.clone(),
                artist: la.track.artist.clone(),
                duration_ms: la.track.duration.as_millis() as u64,
            },
            play_now: true,
        })
    });

    // Waiting: Ana și Bob încarcă piesa în pauză (Bob o găsește după hash,
    // deși fișierul lui are alt nume). Cip nu o are.
    let (_, ana_load) = ana.wait_for(|e| matches!(e, Ev::Load { .. })).await;
    let (_, bob_load) = bob.wait_for(|e| matches!(e, Ev::Load { .. })).await;
    assert!(matches!(&ana_load, Ev::Load { path, paused: true } if path.ends_with("la.wav")));
    assert!(
        matches!(&bob_load, Ev::Load { path, paused: true } if path.ends_with("piesa-mea-preferata.wav"))
    );

    // Toți au răspuns (Cip cu „lipsește"), deci serverul pornește fără
    // să aștepte timeout-ul: Ana și Bob încep în ACELAȘI moment.
    let (t_ana, start_ana) = ana.wait_for(|e| matches!(e, Ev::Resume { .. })).await;
    let (t_bob, start_bob) = bob.wait_for(|e| matches!(e, Ev::Resume { .. })).await;
    let gap = if t_ana > t_bob {
        t_ana - t_bob
    } else {
        t_bob - t_ana
    };
    eprintln!("diferența la pornire între Ana și Bob: {:.2} ms", ms(gap));
    assert!(
        gap < Duration::from_millis(15),
        "au pornit la {:.1} ms distanță",
        ms(gap)
    );
    for start in [start_ana, start_bob] {
        let Ev::Resume { position } = start else {
            unreachable!()
        };
        assert!(
            position < Duration::from_millis(15),
            "pornesc de la început: {position:?}"
        );
    }

    // Cip: liniște, iar UI-ul lui știe că piesa îi lipsește.
    assert!(
        !cip.log()
            .iter()
            .any(|(_, e)| matches!(e, Ev::Load { .. } | Ev::Resume { .. }))
    );
    let missing = cip.local.lock().unwrap().clone().unwrap().missing;
    assert_eq!(missing.len(), 1, "piesa e marcată „Lipsește la tine”");
    assert!(
        ana.local
            .lock()
            .unwrap()
            .clone()
            .unwrap()
            .missing
            .is_empty()
    );

    // PAUZĂ de la Bob, după ~0,5 s: amândoi se opresc în același moment, la aceeași poziție.
    tokio::time::sleep(Duration::from_millis(500)).await;
    bob.client(|c| c.room_request(RoomRequest::Pause));
    let (p_ana, pause_ana) = ana.wait_for(|e| matches!(e, Ev::Pause { .. })).await;
    let (p_bob, pause_bob) = bob.wait_for(|e| matches!(e, Ev::Pause { .. })).await;
    let gap = if p_ana > p_bob {
        p_ana - p_bob
    } else {
        p_bob - p_ana
    };
    let (Ev::Pause { position: pos_a }, Ev::Pause { position: pos_b }) = (pause_ana, pause_bob)
    else {
        unreachable!()
    };
    let pos_gap = pos_a.abs_diff(pos_b);
    eprintln!(
        "pauză: diferență în timp {:.2} ms, în poziție {:.2} ms (poziție ~{:.0} ms)",
        ms(gap),
        ms(pos_gap),
        ms(pos_a)
    );
    assert!(gap < Duration::from_millis(15));
    assert!(pos_gap < Duration::from_millis(15));
    assert!(
        pos_a > Duration::from_millis(400),
        "a mers ~0,8 s înainte de pauză: {pos_a:?}"
    );
}

/// Un proxy TCP pe care îl putem „tăia" (cădere de rețea).
struct Proxy {
    url: String,
    conns: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
}

impl Proxy {
    async fn start(server_url: &str) -> Self {
        let upstream: std::net::SocketAddr = server_url
            .trim_start_matches("ws://")
            .trim_end_matches("/ws")
            .parse()
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let conns: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>> = Arc::default();
        let list = conns.clone();
        tokio::spawn(async move {
            loop {
                let (mut inbound, _) = listener.accept().await.unwrap();
                list.lock().unwrap().push(tokio::spawn(async move {
                    if let Ok(mut out) = tokio::net::TcpStream::connect(upstream).await {
                        let _ = tokio::io::copy_bidirectional(&mut inbound, &mut out).await;
                    }
                }));
            }
        });
        Self {
            url: format!("ws://{addr}/ws"),
            conns,
        }
    }

    fn cut(&self) {
        for t in self.conns.lock().unwrap().drain(..) {
            t.abort();
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn dupa_reconectare_se_resincronizeaza_din_snapshot() {
    let url = start_server().await;
    let proxy = Proxy::start(&url).await;
    let ana = Participant::start(&url, "Ana", &[("la.wav", 440.0)]).await;
    // Bob trece prin proxy, ca să-i putem tăia rețeaua.
    let bob = Participant::start(&proxy.url, "Bob", &[("la.wav", 440.0)]).await;

    ana.client(|c| c.create_room());
    let code = ana.wait_room().await;
    bob.client(|c| c.join_room(&code));
    bob.wait_room().await;

    let la = ana.library.search("la").unwrap().remove(0);
    ana.client(|c| {
        c.room_request(RoomRequest::AddToQueue {
            track: TrackInfo {
                track_id: la.track.id,
                title: la.track.title.clone(),
                artist: la.track.artist.clone(),
                duration_ms: la.track.duration.as_millis() as u64,
            },
            play_now: true,
        })
    });
    ana.wait_for(|e| matches!(e, Ev::Resume { .. })).await;
    bob.wait_for(|e| matches!(e, Ev::Resume { .. })).await;
    let loads_before = bob
        .log()
        .iter()
        .filter(|(_, e)| matches!(e, Ev::Load { .. }))
        .count();

    // Bob pierde rețeaua; între timp Ana pune pauză.
    proxy.cut();
    tokio::time::sleep(Duration::from_millis(200)).await;
    ana.client(|c| c.room_request(RoomRequest::Pause));
    let (_, ana_pause) = ana.wait_for(|e| matches!(e, Ev::Pause { .. })).await;

    // Bob se reconectează singur, primește snapshot-ul camerei (cu pauza)
    // și se oprește la aceeași poziție, fără să reîncarce piesa.
    let (_, bob_pause) = bob.wait_for(|e| matches!(e, Ev::Pause { .. })).await;
    let (Ev::Pause { position: pa }, Ev::Pause { position: pb }) = (ana_pause, bob_pause) else {
        unreachable!()
    };
    eprintln!(
        "după reconectare: poziția la pauză diferă cu {:.2} ms",
        ms(pa.abs_diff(pb))
    );
    assert!(
        pa.abs_diff(pb) < Duration::from_millis(40),
        "{pa:?} vs {pb:?}"
    );
    let loads_after = bob
        .log()
        .iter()
        .filter(|(_, e)| matches!(e, Ev::Load { .. }))
        .count();
    assert_eq!(loads_after, loads_before, "aceeași piesă nu se reîncarcă");

    // Reluarea de după reconectare pornește din nou deodată.
    let resumes = |p: &Participant| {
        p.log()
            .iter()
            .filter(|(_, e)| matches!(e, Ev::Resume { .. }))
            .count()
    };
    let (ra, rb) = (resumes(&ana), resumes(&bob));
    ana.client(|c| c.room_request(RoomRequest::Resume));
    let wait_resume = |p: &Participant, n: usize| {
        let log = p.audio.0.clone();
        async move {
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    let found = log
                        .lock()
                        .unwrap()
                        .log
                        .iter()
                        .filter(|(_, e)| matches!(e, Ev::Resume { .. }))
                        .nth(n)
                        .map(|(t, _)| *t);
                    if let Some(t) = found {
                        return t;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap()
        }
    };
    let ta = wait_resume(&ana, ra).await;
    let tb = wait_resume(&bob, rb).await;
    let gap = if ta > tb { ta - tb } else { tb - ta };
    eprintln!("reluare după reconectare: diferență {:.2} ms", ms(gap));
    assert!(gap < Duration::from_millis(15));
}
