//! Bucla din fundal a clientului: conectare, sesiune, reconectare.

use crate::explain;
use crate::{
    ConnectionState, ConnectionStatus, NetCommand, NetConfig, NetEvent, RoomRequest, Shared,
};
use futures_util::{SinkExt, StreamExt};
use natrix_protocol::{ClientMessage, ErrorCode, PROTOCOL_VERSION, ServerMessage};
use natrix_sync::{Sample, low_power};
use rand::RngExt;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

/// Primul și ultimul pas al backoff-ului.
const BACKOFF_START: Duration = Duration::from_millis(500);
const BACKOFF_MAX: Duration = Duration::from_secs(10);
/// Cât așteptăm o conectare. (Sistemul ar aștepta peste un minut dacă adresa
/// nu răspunde deloc, de ex. cu Tailscale oprit.)
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Dacă un Ping rămâne fără răspuns atât timp, considerăm conexiunea moartă.
const PONG_TIMEOUT: Duration = Duration::from_secs(8);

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
    /// Starea și ceasul, împărțite cu `NetClient`.
    shared: Arc<Shared>,
    /// Camera în care VREM să fim; după reconectare reintrăm în ea.
    desired_room: Option<String>,
    /// Ultima versiune a stării camerei primită de la server. O punem în
    /// fiecare cerere; serverul respinge cererile pe versiuni vechi.
    room_version: u64,
}

pub(crate) async fn run(
    config: NetConfig,
    mut commands: mpsc::UnboundedReceiver<NetCommand>,
    events: mpsc::UnboundedSender<NetEvent>,
    shared: Arc<Shared>,
) {
    let mut client = Client {
        config,
        events,
        shared,
        desired_room: None,
        room_version: 0,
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

        let connecting = tokio_tungstenite::connect_async(client.config.url.as_str());
        let end = match tokio::time::timeout(CONNECT_TIMEOUT, connecting).await {
            Ok(Ok((ws, _))) => client.session(ws, &mut commands, &mut backoff).await,
            Ok(Err(e)) => {
                tracing::warn!("conectare la {}: {e}", client.config.url);
                SessionEnd::Lost(explain::connect_error(&client.config.url, &e))
            }
            Err(_) => SessionEnd::Lost(explain::unreachable(&client.config.url)),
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
                    s.clock_synced = false;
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
                    Some(NetCommand::Voice(_) | NetCommand::Wake) => {}
                    Some(NetCommand::CreateRoom) | Some(NetCommand::Room(_)) => client.local_error("Nu ești conectat la server. Încearcă din nou în câteva secunde."),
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

        // Conexiune nouă = poate alt drum prin rețea: măsurăm ceasul din nou,
        // cu Ping-uri dese. Primul Ping pleacă imediat.
        self.shared.clock.lock().unwrap().reset();
        let mut next_ping = tokio::time::Instant::now();
        // Până când așteptăm răspuns la cel mai vechi Ping fără Pong (pentru
        // detectarea conexiunii moarte, oricât de rare ar fi ping-urile).
        let mut pong_deadline: Option<tokio::time::Instant> = None;

        loop {
            tokio::select! {
                frame = ws.next() => {
                    let text = match frame {
                        Some(Ok(Message::Text(t))) => t,
                        Some(Ok(Message::Close(_))) | None => return SessionEnd::Lost("serverul a închis conexiunea".into()),
                        Some(Ok(_)) => continue,
                        Some(Err(e)) => return SessionEnd::Lost(format!("eroare de rețea: {e}")),
                    };
                    let msg = match ServerMessage::from_json(&text) {
                        Ok(m) => m,
                        Err(e) => {
                            tracing::warn!("mesaj necunoscut de la server: {e}");
                            continue;
                        }
                    };
                    if matches!(msg, ServerMessage::Pong { .. }) {
                        pong_deadline = None;
                    }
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
                            // Înainte de `Welcome` doar o ținem minte: intrarea
                            // o face `on_server`, altfel am intra de două ori.
                            let (state, current) = {
                                let s = self.shared.status.lock().unwrap();
                                (s.state, s.room.clone())
                            };
                            if state != ConnectionState::Connected {
                                continue;
                            }
                            // Serverul nu ne mută singur dintr-o cameră în alta.
                            if current.is_some_and(|c| c != code)
                                && let Err(e) = send(&mut ws, &ClientMessage::LeaveRoom).await
                            {
                                return SessionEnd::Lost(e);
                            }
                            ClientMessage::JoinRoom { code }
                        }
                        Some(NetCommand::LeaveRoom) => {
                            self.desired_room = None;
                            ClientMessage::LeaveRoom
                        }
                        Some(NetCommand::Room(r)) => self.room_message(r),
                        Some(NetCommand::Voice(m)) => m,
                        Some(NetCommand::Wake) => {
                            next_ping = tokio::time::Instant::now();
                            continue;
                        }
                    };
                    if let Err(e) = send(&mut ws, &msg).await {
                        return SessionEnd::Lost(e);
                    }
                }
                _ = tokio::time::sleep_until(next_ping) => {
                    let client_time_ms = self.shared.local_now_ms() as u64;
                    if let Err(e) = send(&mut ws, &ClientMessage::Ping { client_time_ms }).await {
                        return SessionEnd::Lost(e);
                    }
                    let now = tokio::time::Instant::now();
                    pong_deadline.get_or_insert(now + PONG_TIMEOUT);
                    // Des la început (1 s), rar după ce ceasul e stabil (10 s).
                    let (stable, interval) = {
                        let clock = self.shared.clock.lock().unwrap();
                        (clock.is_stable(), clock.next_ping_interval())
                    };
                    let low_power = self.shared.low_power.load(Ordering::Relaxed);
                    next_ping = now + if stable && low_power { low_power::PING_INTERVAL } else { interval };
                }
                _ = tokio::time::sleep_until(pong_deadline.unwrap_or(next_ping)), if pong_deadline.is_some() => {
                    return SessionEnd::Lost("serverul nu mai răspunde".into());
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
                tracing::info!("conectat la {}", self.config.url);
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
            ServerMessage::PlaybackUpdate { version, .. }
            | ServerMessage::QueueUpdate { version, .. }
            | ServerMessage::HostOnlyChanged { version, .. } => {
                self.room_version = *version;
            }
            ServerMessage::RoomJoined { code, version, .. } => {
                tracing::info!("sunt în camera {code}");
                self.room_version = *version;
                self.desired_room = Some(code.clone());
                let code = code.clone();
                self.update(|s| s.room = Some(code));
            }
            ServerMessage::RoomLeft => {
                // La mutarea în altă cameră, `desired_room` e deja cea nouă.
                if self.desired_room == self.shared.status.lock().unwrap().room {
                    self.desired_room = None;
                }
                self.update(|s| s.room = None);
            }
            ServerMessage::Pong {
                client_time_ms,
                server_recv_ms,
                server_send_ms,
            } => {
                // t3: momentul primirii, cât mai aproape de sosire.
                let t3 = self.shared.local_now_ms() as u64;
                let sample = Sample {
                    t0: *client_time_ms,
                    t1: *server_recv_ms,
                    t2: *server_send_ms,
                    t3,
                };
                let (rtt, min_rtt, offset, error, synced) = {
                    let mut clock = self.shared.clock.lock().unwrap();
                    clock.add(sample);
                    (
                        clock.last_rtt_ms(),
                        clock.min_rtt_ms(),
                        clock.offset_ms(),
                        clock.error_bound_ms(),
                        clock.is_stable(),
                    )
                };
                self.update(|s| {
                    s.rtt_ms = rtt.map(|r| r.round() as u64);
                    s.min_rtt_ms = min_rtt.map(|r| r.round() as u64);
                    s.offset_ms = offset;
                    s.offset_error_ms = error;
                    s.clock_synced = synced;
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

    /// Transformă o cerere în mesaj, cu versiunea curentă a camerei.
    fn room_message(&self, r: RoomRequest) -> ClientMessage {
        let version = self.room_version;
        match r {
            RoomRequest::Play(queue_item_id) => ClientMessage::RequestPlay {
                version,
                queue_item_id,
            },
            RoomRequest::Pause => ClientMessage::RequestPause { version },
            RoomRequest::Resume => ClientMessage::RequestResume { version },
            RoomRequest::Seek(position_ms) => ClientMessage::RequestSeek {
                version,
                position_ms,
            },
            RoomRequest::Skip => ClientMessage::RequestSkip { version },
            RoomRequest::AddToQueue { track, play_now } => ClientMessage::AddToQueue {
                version,
                track,
                play_now,
            },
            RoomRequest::Remove(queue_item_id) => ClientMessage::RemoveFromQueue {
                version,
                queue_item_id,
            },
            RoomRequest::Move {
                queue_item_id,
                to_index,
            } => ClientMessage::MoveInQueue {
                version,
                queue_item_id,
                to_index,
            },
            RoomRequest::SetHostOnly(host_only) => {
                ClientMessage::SetHostOnly { version, host_only }
            }
            RoomRequest::Ready {
                queue_item_id,
                found,
            } => ClientMessage::Ready {
                queue_item_id,
                found,
            },
        }
    }

    fn set_state(&self, state: ConnectionState) {
        self.update(|s| s.state = state);
    }

    /// Modifică starea și anunță aplicația.
    fn update(&self, f: impl FnOnce(&mut ConnectionStatus)) {
        let status = {
            let mut s = self.shared.status.lock().unwrap();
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
