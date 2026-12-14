//! Clientul de rețea Natrix.
//!
//! Ține o conexiune WebSocket cu serverul și o repară singur când cade:
//!
//! - **reconectare automată** cu backoff exponențial (0,5 s, 1 s, 2 s … max 10 s);
//! - după reconectare **reintră singur în camera** în care era;
//! - sincronizează ceasul cu serverul prin Ping/Pong (vezi `natrix-sync`):
//!   Ping la fiecare secundă imediat după conectare, apoi la 10 secunde după
//!   ce estimarea s-a stabilizat; expune offset-ul și RTT-ul.
//!
//! Totul rulează pe un task tokio în fundal. Din afară folosești doar
//! [`NetClient`] (comenzi) și fluxul de [`NetEvent`]-uri.
//!
//! ```no_run
//! # async fn exemplu() {
//! use natrix_net::{NetClient, NetConfig, NetEvent};
//! let (client, mut events) = NetClient::connect(NetConfig {
//!     url: "ws://localhost:8080/ws".into(),
//!     name: "Ana".into(),
//!     device_token: None,
//! });
//! client.create_room();
//! while let Some(event) = events.recv().await {
//!     println!("{event:?}");
//! }
//! # }
//! ```

mod explain;
mod session;

use natrix_protocol::{ClientMessage, ServerMessage, TrackInfo};
use natrix_sync::ClockSync;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Cu ce se conectează clientul.
#[derive(Debug, Clone)]
pub struct NetConfig {
    /// Ex. `ws://localhost:8080/ws`.
    pub url: String,
    /// Numele afișat celorlalți.
    pub name: String,
    /// Token-ul salvat de la o conectare anterioară (`None` = dispozitiv nou).
    pub device_token: Option<String>,
}

/// Starea conexiunii, pentru indicatorul verde/galben/roșu din UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ConnectionState {
    /// Prima încercare de conectare.
    Connecting,
    /// Conectat și identificat (`Welcome` primit).
    Connected,
    /// Conexiunea a căzut; reîncercăm.
    Reconnecting,
    /// Oprit definitiv (ex. versiune de protocol incompatibilă).
    Failed,
}

/// Instantaneu al conexiunii.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConnectionStatus {
    pub state: ConnectionState,
    /// Ultimul RTT măsurat, în ms.
    pub rtt_ms: Option<u64>,
    /// RTT-ul eșantionului folosit pentru ceas (practic cel mai mic din
    /// ultimele 8; vezi `natrix_sync::ClockSync`).
    pub min_rtt_ms: Option<u64>,
    /// Cu cât e ceasul serverului înaintea ceasului local al clientului (ms).
    pub offset_ms: Option<f64>,
    /// Eroarea maximă posibilă a offset-ului (ms).
    pub offset_error_ms: Option<f64>,
    /// `true` după ce estimarea ceasului s-a stabilizat (≥ 5 eșantioane).
    pub clock_synced: bool,
    /// Camera curentă, dacă există.
    pub room: Option<String>,
    /// ID-ul public al dispozitivului, după `Welcome`.
    pub device_id: Option<String>,
    /// Motivul ultimei erori de conexiune, dacă e cazul.
    pub last_error: Option<String>,
}

/// Ce primește aplicația de la client.
///
/// `tag = "kind"` => în JS: `{ kind: "Server", message: { type: "RoomJoined", … } }`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind")]
pub enum NetEvent {
    /// Starea conexiunii s-a schimbat (inclusiv RTT nou).
    Status { status: ConnectionStatus },
    /// Serverul ne-a dat (sau confirmat) identitatea; token-ul trebuie salvat local.
    Identity {
        device_id: String,
        device_token: String,
    },
    /// Un mesaj de la server (cameră, membri, erori…).
    Server { message: ServerMessage },
}

/// O cerere către camera curentă. Clientul îi adaugă singur `version`-ul
/// stării camerei pe care a văzut-o ultima dată.
#[derive(Debug, Clone, PartialEq)]
pub enum RoomRequest {
    /// Pornește un element din coadă, sau (fără ID) continuă / pornește prima piesă.
    Play(Option<String>),
    Pause,
    Resume,
    Seek(u64),
    Skip,
    AddToQueue {
        track: TrackInfo,
        play_now: bool,
    },
    Remove(String),
    Move {
        queue_item_id: String,
        to_index: usize,
    },
    SetHostOnly(bool),
    /// Răspunsul la starea Waiting.
    Ready {
        queue_item_id: String,
        found: bool,
    },
}

/// Comenzile trimise task-ului din fundal.
#[derive(Debug)]
pub(crate) enum NetCommand {
    CreateRoom,
    JoinRoom(String),
    LeaveRoom,
    SetName(String),
    Room(RoomRequest),
    /// Un mesaj de voce, trimis ca atare (nu are versiune).
    Voice(ClientMessage),
    /// Am ieșit din modul economic: măsurăm ceasul chiar acum.
    Wake,
    Shutdown,
}

/// Starea împărțită între telecomandă și task-ul din fundal.
#[derive(Debug)]
pub(crate) struct Shared {
    pub status: Mutex<ConnectionStatus>,
    pub clock: Mutex<ClockSync>,
    /// Originea ceasului local (monoton). Toți timpii locali din Ping/Pong
    /// sunt milisecunde de la acest moment.
    pub origin: Instant,
    /// Modul economic (vezi `NetClient::set_low_power`).
    pub low_power: AtomicBool,
}

impl Shared {
    /// Ora locală, în ms de la `origin`.
    pub fn local_now_ms(&self) -> f64 {
        self.origin.elapsed().as_secs_f64() * 1000.0
    }
}

/// „Telecomanda" clientului. Când e distrusă (drop), conexiunea se închide.
#[derive(Debug)]
pub struct NetClient {
    commands: mpsc::UnboundedSender<NetCommand>,
    shared: Arc<Shared>,
}

impl NetClient {
    /// Pornește clientul în fundal (trebuie apelat dintr-un runtime tokio).
    /// Întoarce telecomanda și fluxul de evenimente.
    pub fn connect(config: NetConfig) -> (Self, mpsc::UnboundedReceiver<NetEvent>) {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (evt_tx, evt_rx) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            status: Mutex::new(ConnectionStatus {
                state: ConnectionState::Connecting,
                rtt_ms: None,
                min_rtt_ms: None,
                offset_ms: None,
                offset_error_ms: None,
                clock_synced: false,
                room: None,
                device_id: None,
                last_error: None,
            }),
            clock: Mutex::new(ClockSync::default()),
            origin: Instant::now(),
            low_power: AtomicBool::new(false),
        });
        tokio::spawn(session::run(config, cmd_rx, evt_tx, Arc::clone(&shared)));
        (
            Self {
                commands: cmd_tx,
                shared,
            },
            evt_rx,
        )
    }

    /// Creează o cameră (răspunsul vine ca `ServerMessage::RoomJoined`).
    pub fn create_room(&self) {
        let _ = self.commands.send(NetCommand::CreateRoom);
    }

    /// Intră într-o cameră după cod.
    pub fn join_room(&self, code: impl Into<String>) {
        let _ = self.commands.send(NetCommand::JoinRoom(code.into()));
    }

    /// Iese din camera curentă.
    pub fn leave_room(&self) {
        let _ = self.commands.send(NetCommand::LeaveRoom);
    }

    /// Trimite o cerere de redare / coadă către camera curentă.
    pub fn room_request(&self, request: RoomRequest) {
        let _ = self.commands.send(NetCommand::Room(request));
    }

    /// Trimite un mesaj de voce (`VoiceJoin`, `VoiceLeave`, `SpeakingChanged`,
    /// `MuteChanged`). Dacă nu suntem conectați se pierde: la revenirea în
    /// cameră, vocea o ia oricum de la capăt (vezi `natrix-voice`).
    pub fn voice(&self, message: ClientMessage) {
        let _ = self.commands.send(NetCommand::Voice(message));
    }

    /// Modul economic: cât fereastra e ascunsă, ping-urile se răresc. La
    /// ieșire pleacă imediat unul.
    pub fn set_low_power(&self, on: bool) {
        if self.shared.low_power.swap(on, Ordering::Relaxed) && !on {
            let _ = self.commands.send(NetCommand::Wake);
        }
    }

    /// Schimbă numele afișat (clientul se reconectează și revine în cameră).
    pub fn set_name(&self, name: impl Into<String>) {
        let _ = self.commands.send(NetCommand::SetName(name.into()));
    }

    /// Starea curentă a conexiunii.
    pub fn status(&self) -> ConnectionStatus {
        self.shared.status.lock().unwrap().clone()
    }

    /// Ora estimată a serverului ACUM (ms pe ceasul lui monoton), sau
    /// `None` dacă încă n-am măsurat ceasul.
    pub fn server_now_ms(&self) -> Option<u64> {
        let local = self.shared.local_now_ms();
        let server = self.shared.clock.lock().unwrap().local_to_server(local)?;
        Some(server.max(0.0) as u64)
    }

    /// Momentul local (un `Instant`) care corespunde orei de server date.
    /// Cu el, în Faza 3B, playerul va porni piesa exact „la ora X de server".
    pub fn local_instant_for(&self, server_ms: u64) -> Option<Instant> {
        let local_ms = self
            .shared
            .clock
            .lock()
            .unwrap()
            .server_to_local(server_ms as f64)?;
        let offset = Duration::from_secs_f64(local_ms.abs() / 1000.0);
        if local_ms >= 0.0 {
            self.shared.origin.checked_add(offset)
        } else {
            self.shared.origin.checked_sub(offset)
        }
    }
}

impl Drop for NetClient {
    fn drop(&mut self) {
        let _ = self.commands.send(NetCommand::Shutdown);
    }
}
