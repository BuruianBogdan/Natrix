//! `Voice`: legătura dintre cameră (WebSocket), conexiunea QUIC, microfon și
//! redare. Un task tokio („actor") primește comenzi și mesajele serverului și
//! pornește / oprește restul. Nu știe nimic de Tauri sau de `natrix-net`:
//! mesajele de trimis pleacă printr-un callback.

use crate::capture::{Capture, CaptureSink, InputChoice};
use crate::codec::DEFAULT_BITRATE;
use crate::controls::{VoiceControls, VoiceMode};
use crate::mic_test::{MicTest, TestState};
use crate::permission;
use crate::playout::{self, Arrival, PlayoutControls, PlayoutStats};
use crate::transmit::PacketNumbers;
use crate::transport::{self, Ticket};
use natrix_audio::{VoiceBus, VoiceMix};
use natrix_protocol::{ClientMessage, DeviceId, ErrorCode, ServerMessage};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VoiceState {
    Off,
    Connecting,
    Connected,
}

/// Starea vocii pe acest calculator, pentru interfață.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VoiceStatus {
    pub state: VoiceState,
    /// Microfon oprit de utilizator.
    pub muted: bool,
    /// Nu auzim pe nimeni (și nici nu vorbim).
    pub deafened: bool,
    pub mode: VoiceMode,
    /// De ce nu merge conexiunea de voce.
    pub error: Option<String>,
    /// De ce nu merge microfonul (îi auzim pe ceilalți și așa).
    pub mic_error: Option<String>,
    /// Sistemul nu ne lasă la microfon: utilizatorul trebuie să permită.
    pub mic_blocked: bool,
    /// Testul de microfon (înregistrare + redare locală).
    pub test: TestState,
    pub test_error: Option<String>,
}

/// Cifrele conexiunii, de la ultima intrare în voce.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct VoiceStats {
    /// Octeți UDP (fără antetele IP/UDP) și datagrame UDP, în fiecare sens.
    pub sent_bytes: u64,
    pub sent_datagrams: u64,
    pub received_bytes: u64,
    pub received_datagrams: u64,
    pub rtt_ms: f64,
    /// Pachete de voce primite / refăcute din FEC / ascunse / sosite prea târziu.
    pub voice_received: u64,
    pub voice_recovered: u64,
    pub voice_concealed: u64,
    pub voice_late: u64,
    /// Rezerva curentă a jitter buffer-ului.
    pub buffer_ms: f64,
}

pub type SendMessage = Box<dyn Fn(ClientMessage) + Send + Sync>;
pub type OnStatus = Box<dyn Fn(VoiceStatus) + Send + Sync>;

pub struct VoiceConfig {
    /// A doua intrare a mixerului (vezi `NativeOutput::open_with_voice`).
    pub bus: VoiceBus,
    pub input: InputChoice,
    /// Adresa serverului (`ws://…`); portul de voce îl spune serverul.
    pub server_url: String,
    /// Trimite un mesaj pe WebSocket.
    pub send: SendMessage,
    pub on_status: OnStatus,
}

enum Event {
    Join,
    Leave,
    /// S-a schimbat mutul sau deafen-ul: anunțăm camera și interfața.
    MuteChanged,
    SetVolumes(HashMap<DeviceId, f32>),
    TestStart,
    /// Opritul din buton sau sfârșitul timpului (`Some(id)`).
    TestRecorded(Option<u16>),
    TestPlayed(u16),
    SetInput(InputChoice),
    SetServer(String),
    Server(ServerMessage),
    /// Rezultatul încercării de conectare `epoch`.
    Dialed(u64, Result<quinn::Connection, String>),
    /// Conexiunea `epoch` a căzut.
    Lost(u64, String),
    Speaking(u64, bool),
    Mic(u64, Option<String>),
}

struct Shared {
    duck: Arc<VoiceMix>,
    controls: Arc<VoiceControls>,
    status: Mutex<VoiceStatus>,
    playout: Arc<Mutex<PlayoutStats>>,
    playout_controls: Arc<PlayoutControls>,
    conn: Mutex<Option<quinn::Connection>>,
}

/// Telecomanda vocii. La drop, vocea se oprește.
pub struct Voice {
    events: mpsc::UnboundedSender<Event>,
    shared: Arc<Shared>,
}

impl Voice {
    /// Pornește actorul (trebuie apelată dintr-un runtime tokio).
    pub fn spawn(config: VoiceConfig) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let controls = Arc::new(VoiceControls::default());
        let shared = Arc::new(Shared {
            duck: Arc::clone(config.bus.mix()),
            status: Mutex::new(VoiceStatus {
                state: VoiceState::Off,
                muted: false,
                deafened: false,
                mode: controls.mode(),
                error: None,
                mic_error: None,
                mic_blocked: false,
                test: TestState::Off,
                test_error: None,
            }),
            controls,
            playout: Arc::default(),
            playout_controls: Arc::default(),
            conn: Mutex::new(None),
        });
        let actor = Actor {
            config,
            // Referință slabă: dacă `Voice` dispare, canalul se închide.
            events: tx.downgrade(),
            shared: Arc::clone(&shared),
            wanted: false,
            in_room: false,
            epoch: 0,
            retry_at: None,
            backoff: RETRY_START,
            session: None,
            speakers: HashMap::new(),
            volumes: HashMap::new(),
            test: None,
            next_test: 0,
        };
        tokio::spawn(actor.run(rx));
        Self { events: tx, shared }
    }

    fn post(&self, e: Event) {
        let _ = self.events.send(e);
    }

    /// Intră în vocea camerei curente.
    pub fn join(&self) {
        self.post(Event::Join);
    }

    pub fn leave(&self) {
        self.post(Event::Leave);
    }

    /// Pornirea microfonului anulează și deafen-ul (altfel n-ar avea efect).
    pub fn set_muted(&self, muted: bool) {
        self.update_mute(|s| {
            s.muted = muted;
            s.deafened &= muted;
        });
    }

    /// „Deafen": nu mai auzi pe nimeni și nu te mai aude nimeni. La oprire,
    /// microfonul revine cum era înainte.
    pub fn set_deafened(&self, deafened: bool) {
        self.update_mute(|s| s.deafened = deafened);
    }

    fn update_mute(&self, f: impl FnOnce(&mut VoiceStatus)) {
        let (muted, deafened) = {
            let mut s = self.shared.status.lock().unwrap();
            f(&mut s);
            (s.muted || s.deafened, s.deafened)
        };
        // Se aplică imediat, nu când ajunge comanda la actor.
        self.shared.controls.set_muted(muted);
        self.shared.playout_controls.set_deafened(deafened);
        self.post(Event::MuteChanged);
    }

    /// Volumul fiecărui prieten, după ID-ul dispozitivului (1 = normal, max. 2).
    pub fn set_volumes(&self, volumes: HashMap<DeviceId, f32>) {
        self.post(Event::SetVolumes(volumes));
    }

    /// Cu câți dB scade muzica atunci când vorbește cineva (0 = deloc).
    pub fn set_duck_db(&self, db: f32) {
        self.shared.duck.set_duck_db(db);
    }

    /// Test de microfon: înregistrează câteva secunde, apoi le redă exact cum
    /// le-ar auzi prietenii (prelucrare + Opus). Nimic nu pleacă în cameră.
    pub fn start_test(&self) {
        self.post(Event::TestStart);
    }

    /// Încheie înregistrarea mai devreme (sau oprește redarea testului).
    pub fn stop_test(&self) {
        self.post(Event::TestRecorded(None));
    }

    pub fn set_mode(&self, mode: VoiceMode) {
        self.shared.controls.set_mode(mode);
        self.shared.status.lock().unwrap().mode = mode;
    }

    pub fn set_ptt_pressed(&self, pressed: bool) {
        self.shared.controls.set_ptt_pressed(pressed);
    }

    /// Schimbă microfonul (imediat, dacă suntem în voce).
    pub fn set_input(&self, input: InputChoice) {
        self.post(Event::SetInput(input));
    }

    /// Alt server: vocea se oprește.
    pub fn set_server_url(&self, url: String) {
        self.post(Event::SetServer(url));
    }

    /// De chemat pentru fiecare mesaj primit de la server.
    pub fn on_server(&self, msg: &ServerMessage) {
        if matches!(
            msg,
            ServerMessage::RoomJoined { .. }
                | ServerMessage::RoomLeft
                | ServerMessage::VoiceToken { .. }
                | ServerMessage::VoiceJoined { .. }
                | ServerMessage::VoiceLeft { .. }
                | ServerMessage::Error { .. }
        ) {
            self.post(Event::Server(msg.clone()));
        }
    }

    pub fn status(&self) -> VoiceStatus {
        self.shared.status.lock().unwrap().clone()
    }

    pub fn controls(&self) -> &VoiceControls {
        &self.shared.controls
    }

    /// `None` dacă nu suntem conectați la voce.
    pub fn stats(&self) -> Option<VoiceStats> {
        let guard = self.shared.conn.lock().unwrap();
        let conn = guard.as_ref()?;
        let s = conn.stats();
        let p = *self.shared.playout.lock().unwrap();
        Some(VoiceStats {
            sent_bytes: s.udp_tx.bytes,
            sent_datagrams: s.udp_tx.datagrams,
            received_bytes: s.udp_rx.bytes,
            received_datagrams: s.udp_rx.datagrams,
            rtt_ms: s.path.rtt.as_secs_f64() * 1_000.0,
            voice_received: p.jitter.received,
            voice_recovered: p.jitter.recovered,
            voice_concealed: p.jitter.concealed,
            voice_late: p.jitter.late,
            buffer_ms: p.buffer_ms,
        })
    }
}

const RETRY_START: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(10);
/// Cât așteptăm `VoiceToken` după `VoiceJoin`.
const TOKEN_TIMEOUT: Duration = Duration::from_secs(5);

/// Tot ce trăiește cât suntem conectați; la drop se opresc toate.
struct Session {
    conn: quinn::Connection,
    capture: Option<Capture>,
    /// Spre firul de redare (și testul de microfon redă tot pe aici).
    packets: Sender<Arrival>,
    numbers: PacketNumbers,
}

impl Drop for Session {
    fn drop(&mut self) {
        // Închide și task-ul de recepție, deci și firul de redare.
        self.conn.close(0u32.into(), b"");
    }
}

struct Actor {
    config: VoiceConfig,
    events: mpsc::WeakUnboundedSender<Event>,
    shared: Arc<Shared>,
    /// Utilizatorul vrea să fie în voce (și după o cădere de rețea).
    wanted: bool,
    in_room: bool,
    /// Crește la fiecare conexiune; evenimentele celor vechi se ignoră.
    epoch: u64,
    retry_at: Option<Instant>,
    backoff: Duration,
    session: Option<Session>,
    /// Cine e în voce: dispozitiv → ID-ul din pachete.
    speakers: HashMap<DeviceId, u16>,
    volumes: HashMap<DeviceId, f32>,
    test: Option<MicTest>,
    next_test: u16,
}

impl Actor {
    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Event>) {
        loop {
            let retry = self.retry_at;
            tokio::select! {
                e = rx.recv() => match e {
                    Some(e) => self.handle(e),
                    None => break,
                },
                _ = tokio::time::sleep_until(retry.unwrap_or_else(Instant::now).into()),
                    if retry.is_some() => self.request(),
            }
        }
        self.disconnect();
    }

    fn handle(&mut self, e: Event) {
        match e {
            Event::Join => {
                if !self.in_room {
                    return self.status(|s| s.error = Some("intră întâi într-o cameră".into()));
                }
                if !self.wanted {
                    self.wanted = true;
                    self.backoff = RETRY_START;
                    self.request();
                }
            }
            Event::Leave => {
                if self.wanted {
                    self.off(None);
                    (self.config.send)(ClientMessage::VoiceLeave);
                }
            }
            Event::MuteChanged => {
                self.status(|_| {});
                if self.session.is_some() {
                    let muted = self.shared.controls.muted();
                    (self.config.send)(ClientMessage::MuteChanged { muted });
                }
            }
            Event::SetVolumes(volumes) => {
                self.volumes = volumes;
                self.apply_volumes();
            }
            Event::TestStart => self.test_start(),
            Event::TestRecorded(id) => self.test_recorded(id),
            Event::TestPlayed(id) => {
                if self.test.as_ref().is_some_and(|t| t.id() == id) {
                    self.test_end(None);
                }
            }
            Event::SetInput(input) => {
                self.config.input = input;
                if self.session.is_some() {
                    self.start_capture();
                }
            }
            Event::SetServer(url) => {
                self.config.server_url = url;
                self.in_room = false;
                self.off(None);
            }
            Event::Server(msg) => self.on_server(msg),
            Event::Dialed(epoch, result) if epoch == self.epoch && self.wanted => match result {
                Ok(conn) => self.connected(conn),
                Err(e) => self.retry(e),
            },
            // O conexiune sosită după ce ne-am răzgândit: o închidem.
            Event::Dialed(_, Ok(conn)) => conn.close(0u32.into(), b""),
            Event::Lost(epoch, reason) if epoch == self.epoch && self.session.is_some() => {
                self.retry(reason)
            }
            Event::Speaking(epoch, speaking) if epoch == self.epoch => {
                (self.config.send)(ClientMessage::SpeakingChanged { speaking })
            }
            Event::Mic(epoch, error) if epoch == self.epoch => self.status(|s| s.mic_error = error),
            _ => {} // de la o conexiune veche
        }
    }

    fn on_server(&mut self, msg: ServerMessage) {
        match msg {
            // Și după o reconectare: serverul ne-a scos din voce cât am lipsit.
            ServerMessage::RoomJoined { voice, .. } => {
                self.speakers = voice
                    .into_iter()
                    .map(|v| (v.device_id, v.speaker_id))
                    .collect();
                self.apply_volumes();
                self.in_room = true;
                if self.wanted {
                    self.backoff = RETRY_START;
                    self.request();
                }
            }
            ServerMessage::VoiceJoined { member } => {
                self.speakers.insert(member.device_id, member.speaker_id);
                self.apply_volumes();
            }
            ServerMessage::VoiceLeft { device_id, .. } => {
                self.speakers.remove(&device_id);
            }
            ServerMessage::RoomLeft => {
                self.in_room = false;
                self.off(None);
            }
            ServerMessage::VoiceToken {
                token,
                port,
                fingerprint,
                ..
            } if self.wanted => {
                let Some(host) = transport::host_of(&self.config.server_url) else {
                    return self.off(Some("adresa serverului nu e validă".into()));
                };
                self.disconnect();
                self.retry_at = None;
                let ticket = Ticket {
                    host,
                    port,
                    fingerprint,
                    token,
                };
                let (events, epoch) = (self.events.clone(), self.epoch);
                tokio::spawn(async move {
                    let result = transport::connect(&ticket).await;
                    if let Some(tx) = events.upgrade() {
                        let _ = tx.send(Event::Dialed(epoch, result));
                    }
                });
            }
            ServerMessage::Error {
                code: ErrorCode::VoiceUnavailable,
                message,
            } => self.off(Some(message)),
            _ => {}
        }
    }

    /// Cere un token nou. Dacă nu vine (WebSocket căzut), mai încercăm.
    fn request(&mut self) {
        self.disconnect();
        self.retry_at = None;
        if !self.in_room {
            return; // `RoomJoined` ne trezește
        }
        self.status(|s| s.state = VoiceState::Connecting);
        (self.config.send)(ClientMessage::VoiceJoin);
        self.retry_at = Some(Instant::now() + TOKEN_TIMEOUT);
    }

    fn retry(&mut self, reason: String) {
        tracing::warn!("vocea: {reason}; reîncerc în {:?}", self.backoff);
        self.disconnect();
        self.status(|s| {
            s.state = VoiceState::Connecting;
            s.error = Some(reason);
        });
        self.retry_at = Some(Instant::now() + self.backoff);
        self.backoff = (self.backoff * 2).min(RETRY_MAX);
    }

    fn off(&mut self, error: Option<String>) {
        self.wanted = false;
        self.retry_at = None;
        self.disconnect();
        self.shared.controls.set_ptt_pressed(false);
        self.status(|s| {
            s.state = VoiceState::Off;
            s.error = error;
            s.mic_error = None;
        });
    }

    fn disconnect(&mut self) {
        self.epoch += 1;
        self.session = None;
        *self.shared.conn.lock().unwrap() = None;
    }

    /// Volumele sunt salvate per prieten; redarea le vrea per ID din pachete.
    fn apply_volumes(&self) {
        let volumes = self
            .speakers
            .iter()
            .filter_map(|(device, &id)| self.volumes.get(device).map(|&v| (id, v)))
            .collect();
        self.shared.playout_controls.set_volumes(volumes);
    }

    fn test_start(&mut self) {
        if self.test.is_some() {
            return;
        }
        // Cât durează testul, camera nu ne aude.
        if let Some(session) = &mut self.session
            && session.capture.take().is_some()
        {
            (self.config.send)(ClientMessage::SpeakingChanged { speaking: false });
        }
        let id = playout::TEST_SPEAKERS + self.next_test % 0xFF;
        self.next_test += 1;
        let (timer, mic) = (self.events.clone(), self.events.clone());
        let epoch = self.epoch;
        let test = MicTest::record(
            id,
            self.config.input.clone(),
            Arc::clone(&self.shared.controls),
            self.config.bus.clone(),
            Box::new(move |e| {
                if let Some(tx) = mic.upgrade() {
                    let _ = tx.send(Event::Mic(epoch, e));
                }
            }),
            move || {
                if let Some(tx) = timer.upgrade() {
                    let _ = tx.send(Event::TestRecorded(Some(id)));
                }
            },
        );
        match test {
            Ok(test) => {
                self.test = Some(test);
                self.status(|s| {
                    s.test = TestState::Recording;
                    s.test_error = None;
                });
            }
            Err(e) => self.test_end(Some(e)),
        }
    }

    fn test_recorded(&mut self, id: Option<u16>) {
        let Some(test) = &mut self.test else { return };
        if id.is_some_and(|id| id != test.id()) {
            return; // cronometrul unui test vechi
        }
        if test.is_playing() {
            if id.is_none() {
                self.test_end(None); // oprit din buton în timpul redării
            }
            return;
        }
        let sender = match &self.session {
            Some(s) => Ok(s.packets.clone()),
            None => playout::start(
                self.config.bus.clone(),
                Arc::clone(&self.shared.playout_controls),
                Arc::clone(&self.shared.playout),
            ),
        };
        let (events, id) = (self.events.clone(), test.id());
        let result = sender.and_then(|tx| {
            test.play(tx, move || {
                if let Some(tx) = events.upgrade() {
                    let _ = tx.send(Event::TestPlayed(id));
                }
            })
        });
        match result {
            Ok(()) => self.status(|s| s.test = TestState::Playing),
            Err(e) => self.test_end(Some(e)),
        }
    }

    fn test_end(&mut self, error: Option<String>) {
        self.test = None;
        self.status(|s| {
            s.test = TestState::Off;
            s.test_error = error;
        });
        if self.session.as_ref().is_some_and(|s| s.capture.is_none()) {
            self.start_capture();
        }
    }

    fn connected(&mut self, conn: quinn::Connection) {
        if self.test.is_some() {
            self.test_end(None);
        }
        *self.shared.playout.lock().unwrap() = PlayoutStats::default();
        let packets = match playout::start(
            self.config.bus.clone(),
            Arc::clone(&self.shared.playout_controls),
            Arc::clone(&self.shared.playout),
        ) {
            Ok(tx) => tx,
            Err(e) => return self.off(Some(e)),
        };
        let test_packets = packets.clone();
        // Recepția: datagrame → firul de redare.
        let (events, epoch, c) = (self.events.clone(), self.epoch, conn.clone());
        tokio::spawn(async move {
            let reason = loop {
                match c.read_datagram().await {
                    Ok(data) => {
                        if packets.send((data, Instant::now())).is_err() {
                            break "redarea vocii s-a oprit".to_string();
                        }
                    }
                    Err(e) => break format!("conexiunea de voce a căzut: {e}"),
                }
            };
            if let Some(tx) = events.upgrade() {
                let _ = tx.send(Event::Lost(epoch, reason));
            }
        });
        *self.shared.conn.lock().unwrap() = Some(conn.clone());
        self.session = Some(Session {
            conn,
            capture: None,
            packets: test_packets,
            numbers: PacketNumbers::default(),
        });
        self.backoff = RETRY_START;
        self.status(|s| {
            s.state = VoiceState::Connected;
            s.error = None;
            s.mic_error = None;
        });
        let muted = self.shared.controls.muted();
        (self.config.send)(ClientMessage::MuteChanged { muted });
        self.start_capture();
    }

    fn start_capture(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        // Cea veche se oprește înainte să pornească cea nouă.
        if session.capture.take().is_some() {
            (self.config.send)(ClientMessage::SpeakingChanged { speaking: false });
        }
        let conn = session.conn.clone();
        let (speaking, mic, epoch) = (self.events.clone(), self.events.clone(), self.epoch);
        let result = Capture::start(
            self.config.input.clone(),
            DEFAULT_BITRATE,
            Arc::clone(&self.shared.controls),
            self.config.bus.clone(),
            CaptureSink {
                packet: Box::new(move |p| {
                    // Nu așteaptă: pune pachetul în coada quinn. Dacă a căzut
                    // conexiunea, află task-ul de recepție.
                    let _ = conn.send_datagram(bytes::Bytes::copy_from_slice(p));
                }),
                speaking: Box::new(move |on| {
                    if let Some(tx) = speaking.upgrade() {
                        let _ = tx.send(Event::Speaking(epoch, on));
                    }
                }),
                error: Box::new(move |e| {
                    if let Some(tx) = mic.upgrade() {
                        let _ = tx.send(Event::Mic(epoch, e));
                    }
                }),
            },
            session.numbers.clone(),
            false,
        );
        match result {
            Ok(c) => session.capture = Some(c),
            Err(e) => self.status(|s| s.mic_error = Some(e)),
        }
    }

    /// Modifică starea și anunță interfața.
    fn status(&self, f: impl FnOnce(&mut VoiceStatus)) {
        let status = {
            let mut s = self.shared.status.lock().unwrap();
            f(&mut s);
            let blocked = |e: &Option<String>| e.as_deref() == Some(permission::DENIED);
            s.mic_blocked = blocked(&s.mic_error) || blocked(&s.test_error);
            s.clone()
        };
        (self.config.on_status)(status);
    }
}
