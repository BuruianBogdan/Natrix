//! Bucla din fundal a clientului: conectare, sesiune, reconectare.

use crate::{ConnectionState, ConnectionStatus, NetCommand, NetConfig, NetEvent};
use futures_util::{SinkExt, StreamExt};
use natrix_protocol::{ClientMessage, ErrorCode, PROTOCOL_VERSION, ServerMessage};
use rand::RngExt;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

/// Cât de des trimitem Ping.
const PING_INTERVAL: Duration = Duration::from_secs(2);
/// Câte măsurători RTT păstrăm (pentru minim).
const RTT_WINDOW: usize = 8;
/// Primul și ultimul pas al backoff-ului.
const BACKOFF_START: Duration = Duration::from_millis(500);
const BACKOFF_MAX: Duration = Duration::from_secs(10);
/// Dacă serverul nu răspunde deloc atât timp, considerăm conexiunea moartă.
const DEAD_AFTER: Duration = Duration::from_secs(8);

/// Cum s-a terminat o sesiune.
enum SessionEnd {
    /// Conexiunea a căzut: reîncercăm.
    Lost(String),
    /// Ne reconectăm imediat (ex. nume schimbat, token invalid).
    Reconnect,
    /// Aplicația a cerut oprirea.
    Shutdown,
    /// Nu are rost să reîncercăm (versiune incompatibilă).
    Fatal(String),
}

/// Starea care supraviețuiește între conexiuni.
struct Client {
    config: NetConfig,
    events: mpsc::UnboundedSender<NetEvent>,
    status: Arc<Mutex<ConnectionStatus>>,
    /// Camera în care VREM să fim; după reconectare reintrăm în ea.
    desired_room: Option<String>,
    /// Originea ceasului local pentru Ping (monoton, nu ora din perete).
    clock: Instant,
    rtts: VecDeque<u64>,
}

pub(crate) async fn run(
    config: NetConfig,
    mut commands: mpsc::UnboundedReceiver<NetCommand>,
    events: mpsc::UnboundedSender<NetEvent>,
    status: Arc<Mutex<ConnectionStatus>>,
) {
    let mut client = Client {
        config,
        events,
        status,
        desired_room: None,
        clock: Instant::now(),
        rtts: VecDeque::with_capacity(RTT_WINDOW),
    };
    let mut backoff = BACKOFF_START;
    let mut first = true;

    loop {
        client.set_state(if first {
            ConnectionState::Connecting
        } else {
            ConnectionState::Reconnecting
        });
        first = false;

        let end = match tokio_tungstenite::connect_async(client.config.url.as_str()).await {
            Ok((ws, _)) => client.session(ws, &mut commands, &mut backoff).await,
            Err(e) => SessionEnd::Lost(format!("nu mă pot conecta la {}: {e}", client.config.url)),
        };

        match end {
            SessionEnd::Shutdown => return,
            SessionEnd::Fatal(reason) => {
                tracing::error!("{reason}");
                client.update(|s| {
                    s.state = ConnectionState::Failed;
                    s.last_error = Some(reason);
                    s.room = None;
                });
                // Așteptăm doar oprirea; alte comenzi nu mai au efect.
                while let Some(cmd) = commands.recv().await {
                    if matches!(cmd, NetCommand::Shutdown) {
                        return;
                    }
                }
                return;
            }
            SessionEnd::Reconnect => {
                backoff = BACKOFF_START;
                continue;
            }
            SessionEnd::Lost(reason) => {
                tracing::warn!("{reason}; reîncerc în {backoff:?}");
                client.update(|s| {
                    s.state = ConnectionState::Reconnecting;
                    s.last_error = Some(reason);
                    s.rtt_ms = None;
                });
            }
        }

        // Așteptăm backoff-ul (cu puțin „jitter", ca mulți clienți căzuți
        // odată să nu revină toți în aceeași milisecundă), dar rămânem
        // atenți la comenzi.
        let jitter = rand::rng().random_range(0..=backoff.as_millis() as u64 / 5);
        let wake = tokio::time::Instant::now() + backoff + Duration::from_millis(jitter);
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(wake) => break,
                cmd = commands.recv() => match cmd {
                    None | Some(NetCommand::Shutdown) => return,
                    Some(NetCommand::JoinRoom(code)) => client.desired_room = Some(code),
                    Some(NetCommand::LeaveRoom) => {
                        client.desired_room = None;
                        client.update(|s| s.room = None);
                    }
                    Some(NetCommand::SetName(name)) => client.config.name = name,
                    Some(NetCommand::CreateRoom) => client.local_error("nu ești conectat la server; încearcă din nou în câteva secunde"),
                },
            }
        }
        backoff = (backoff * 2).min(BACKOFF_MAX);
    }
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

impl Client {
    /// O sesiune: de la conectare până când cade conexiunea.
    async fn session(
        &mut self,
        mut ws: Ws,
        commands: &mut mpsc::UnboundedReceiver<NetCommand>,
        backoff: &mut Duration,
    ) -> SessionEnd {
        let hello = ClientMessage::Hello {
            protocol_version: PROTOCOL_VERSION,
            device_token: self.config.device_token.clone(),
            name: self.config.name.clone(),
        };
        if let Err(e) = send(&mut ws, &hello).await {
            return SessionEnd::Lost(e);
        }

        let mut ping = tokio::time::interval(PING_INTERVAL);
        ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last_heard = Instant::now();

        loop {
            tokio::select! {
                frame = ws.next() => {
                    let text = match frame {
                        Some(Ok(Message::Text(t))) => t,
                        Some(Ok(Message::Close(_))) | None => return SessionEnd::Lost("serverul a închis conexiunea".into()),
                        Some(Ok(_)) => continue,
                        Some(Err(e)) => return SessionEnd::Lost(format!("eroare de rețea: {e}")),
                    };
                    last_heard = Instant::now();
                    let msg = match ServerMessage::from_json(&text) {
                        Ok(m) => m,
                        Err(e) => {
                            tracing::warn!("mesaj necunoscut de la server: {e}");
                            continue;
                        }
                    };
                    if let Some(end) = self.on_server(msg, &mut ws, backoff).await {
                        return end;
                    }
                }
                cmd = commands.recv() => {
                    let msg = match cmd {
                        None | Some(NetCommand::Shutdown) => {
                            let _ = ws.close(None).await;
                            return SessionEnd::Shutdown;
                        }
                        Some(NetCommand::SetName(name)) => {
                            self.config.name = name;
                            let _ = ws.close(None).await;
                            return SessionEnd::Reconnect;
                        }
                        Some(NetCommand::CreateRoom) => ClientMessage::CreateRoom,
                        Some(NetCommand::JoinRoom(code)) => {
                            self.desired_room = Some(code.clone());
                            ClientMessage::JoinRoom { code }
                        }
                        Some(NetCommand::LeaveRoom) => {
                            self.desired_room = None;
                            ClientMessage::LeaveRoom
                        }
                    };
                    if let Err(e) = send(&mut ws, &msg).await {
                        return SessionEnd::Lost(e);
                    }
                }
                _ = ping.tick() => {
                    if last_heard.elapsed() > DEAD_AFTER {
                        return SessionEnd::Lost("serverul nu mai răspunde".into());
                    }
                    let client_time_ms = self.clock.elapsed().as_millis() as u64;
                    if let Err(e) = send(&mut ws, &ClientMessage::Ping { client_time_ms }).await {
                        return SessionEnd::Lost(e);
                    }
                }
            }
        }
    }

    /// Reacționează la un mesaj de la server. `Some(..)` = sesiunea se termină.
    async fn on_server(
        &mut self,
        msg: ServerMessage,
        ws: &mut Ws,
        backoff: &mut Duration,
    ) -> Option<SessionEnd> {
        match &msg {
            ServerMessage::Welcome {
                device_id,
                device_token,
            } => {
                *backoff = BACKOFF_START;
                self.config.device_token = Some(device_token.clone());
                let _ = self.events.send(NetEvent::Identity {
                    device_id: device_id.clone(),
                    device_token: device_token.clone(),
                });
                self.update(|s| {
                    s.state = ConnectionState::Connected;
                    s.device_id = Some(device_id.clone());
                    s.last_error = None;
                });
                // Reintrăm automat în camera în care eram.
                if let Some(code) = self.desired_room.clone() {
                    tracing::info!("reintru în camera {code}");
                    if let Err(e) = send(ws, &ClientMessage::JoinRoom { code }).await {
                        return Some(SessionEnd::Lost(e));
                    }
                }
                return None; // `Identity` a ținut deja locul lui Welcome
            }
            ServerMessage::RoomJoined { code, .. } => {
                self.desired_room = Some(code.clone());
                let code = code.clone();
                self.update(|s| s.room = Some(code));
            }
            ServerMessage::RoomLeft => {
                self.desired_room = None;
                self.update(|s| s.room = None);
            }
            ServerMessage::Pong { client_time_ms, .. } => {
                let now = self.clock.elapsed().as_millis() as u64;
                let rtt = now.saturating_sub(*client_time_ms);
                if self.rtts.len() == RTT_WINDOW {
                    self.rtts.pop_front();
                }
                self.rtts.push_back(rtt);
                let min = self.rtts.iter().copied().min();
                self.update(|s| {
                    s.rtt_ms = Some(rtt);
                    s.min_rtt_ms = min;
                });
                return None; // nu trimitem fiecare Pong mai departe
            }
            ServerMessage::Error { code, message } => match code {
                ErrorCode::IncompatibleVersion => return Some(SessionEnd::Fatal(message.clone())),
                ErrorCode::InvalidToken => {
                    // Serverul nu ne mai știe (bază ștearsă): cerem identitate nouă.
                    tracing::warn!("token necunoscut pe server; cer unul nou");
                    self.config.device_token = None;
                    return Some(SessionEnd::Reconnect);
                }
                ErrorCode::RoomNotFound => {
                    // Camera dorită nu mai există (ex. reintrare după restart de server).
                    self.desired_room = None;
                    self.update(|s| s.room = None);
                }
                _ => {}
            },
            _ => {}
        }
        let _ = self.events.send(NetEvent::Server { message: msg });
        None
    }

    fn set_state(&self, state: ConnectionState) {
        self.update(|s| s.state = state);
    }

    /// Modifică starea și anunță aplicația.
    fn update(&self, f: impl FnOnce(&mut ConnectionStatus)) {
        let status = {
            let mut s = self.status.lock().unwrap();
            f(&mut s);
            s.clone()
        };
        let _ = self.events.send(NetEvent::Status { status });
    }

    /// O eroare produsă local (fără server), livrată ca orice altă eroare.
    fn local_error(&self, message: &str) {
        let _ = self.events.send(NetEvent::Server {
            message: ServerMessage::error(ErrorCode::Internal, message),
        });
    }
}

async fn send(ws: &mut Ws, msg: &ClientMessage) -> Result<(), String> {
    ws.send(Message::Text(msg.to_json().into()))
        .await
        .map_err(|e| format!("nu pot trimite: {e}"))
}
