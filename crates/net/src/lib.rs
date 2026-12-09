//! Clientul de rețea Natrix.
//!
//! Ține o conexiune WebSocket cu serverul și o repară singur când cade:
//!
//! - **reconectare automată** cu backoff exponențial (0,5 s, 1 s, 2 s … max 10 s);
//! - după reconectare **reintră singur în camera** în care era;
//! - trimite `Ping` la fiecare 2 secunde și păstrează RTT-ul măsurat
//!   (în Faza 3 îl folosim la sincronizarea ceasului).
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

mod session;

use natrix_protocol::ServerMessage;
use serde::Serialize;
use std::sync::{Arc, Mutex};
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConnectionStatus {
    pub state: ConnectionState,
    /// Ultimul RTT măsurat, în ms.
    pub rtt_ms: Option<u64>,
    /// Cel mai mic RTT din ultimele 8 măsurători (cel mai „curat", fără
    /// cozi de așteptare în rețea; vezi modelul SyncPlay din docs/PLAN.md).
    pub min_rtt_ms: Option<u64>,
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

/// Comenzile trimise task-ului din fundal.
#[derive(Debug)]
pub(crate) enum NetCommand {
    CreateRoom,
    JoinRoom(String),
    LeaveRoom,
    SetName(String),
    Shutdown,
}

/// „Telecomanda" clientului. Când e distrusă (drop), conexiunea se închide.
#[derive(Debug)]
pub struct NetClient {
    commands: mpsc::UnboundedSender<NetCommand>,
    status: Arc<Mutex<ConnectionStatus>>,
}

impl NetClient {
    /// Pornește clientul în fundal (trebuie apelat dintr-un runtime tokio).
    /// Întoarce telecomanda și fluxul de evenimente.
    pub fn connect(config: NetConfig) -> (Self, mpsc::UnboundedReceiver<NetEvent>) {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (evt_tx, evt_rx) = mpsc::unbounded_channel();
        let status = Arc::new(Mutex::new(ConnectionStatus {
            state: ConnectionState::Connecting,
            rtt_ms: None,
            min_rtt_ms: None,
            room: None,
            device_id: None,
            last_error: None,
        }));
        tokio::spawn(session::run(config, cmd_rx, evt_tx, Arc::clone(&status)));
        (
            Self {
                commands: cmd_tx,
                status,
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

    /// Schimbă numele afișat (clientul se reconectează și revine în cameră).
    pub fn set_name(&self, name: impl Into<String>) {
        let _ = self.commands.send(NetCommand::SetName(name.into()));
    }

    /// Starea curentă a conexiunii.
    pub fn status(&self) -> ConnectionStatus {
        self.status.lock().unwrap().clone()
    }
}

impl Drop for NetClient {
    fn drop(&mut self) {
        let _ = self.commands.send(NetCommand::Shutdown);
    }
}
