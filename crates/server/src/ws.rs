//! O conexiune WebSocket = un task care citește mesajele clientului.
//!
//! Fluxul: `Hello` (identitate) → `Welcome` → apoi comenzi (CreateRoom,
//! JoinRoom, LeaveRoom, Ping). Scrierea către client se face pe un task
//! separat, alimentat de un canal; așa camera poate trimite mesaje oricând,
//! fără să aștepte după rețea.

use crate::AppState;
use crate::room::{ClientTx, ConnId, RoomCmd, RoomHandle, next_conn_id};
use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use natrix_protocol::{ClientMessage, ErrorCode, PROTOCOL_VERSION, ServerMessage, normalize_code};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

/// Cât așteptăm primul mesaj (`Hello`) înainte să închidem.
const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// Lungimea maximă a numelui afișat.
const MAX_NAME_CHARS: usize = 32;

/// Identitatea clientului după `Hello`.
struct Client {
    device_id: String,
    name: String,
    conn: ConnId,
    tx: ClientTx,
    room: Option<RoomHandle>,
}

pub async fn handle_socket(socket: WebSocket, state: AppState) {
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<ServerMessage>();
    let started = state.started;

    // Task-ul de scriere: tot ce intră în canal pleacă pe WebSocket.
    // Se termină când toate capetele `tx` dispar (conexiunea și camera).
    let writer = tokio::spawn(async move {
        while let Some(mut msg) = rx.recv().await {
            // t2 se pune ACUM, chiar înainte de trimitere, nu când a fost
            // pus Pong-ul în coadă: așa timpul petrecut în coadă nu e
            // socotit drept „drum prin rețea" la estimarea offset-ului.
            if let ServerMessage::Pong { server_send_ms, .. } = &mut msg {
                *server_send_ms = started.elapsed().as_millis() as u64;
            }
            if sink
                .send(Message::Text(msg.to_json().into()))
                .await
                .is_err()
            {
                break;
            }
        }
        let _ = sink.close().await;
    });

    let Some(mut client) = handshake(&mut stream, &tx, &state).await else {
        drop(tx);
        let _ = writer.await;
        return;
    };
    tracing::info!(device_id = %client.device_id, name = %client.name, "client conectat");

    while let Some(Ok(frame)) = stream.next().await {
        // t1 pentru Ping: momentul în care a sosit mesajul, înainte de orice procesare.
        let received_ms = state.started.elapsed().as_millis() as u64;
        let text = match frame {
            Message::Text(t) => t,
            Message::Close(_) => break,
            // Ping/Pong la nivel de WebSocket le tratează axum singur.
            _ => continue,
        };
        match ClientMessage::from_json(&text) {
            Ok(msg) => handle_message(msg, received_ms, &mut client, &state).await,
            Err(e) => send(
                &client.tx,
                ErrorCode::BadMessage,
                format!("mesaj invalid: {e}"),
            ),
        }
    }

    // Conexiunea s-a închis: camera ține locul membrului 60 s.
    if let Some(room) = client.room.take() {
        room.send(RoomCmd::Disconnected {
            device_id: client.device_id.clone(),
            conn: client.conn,
        })
        .await;
    }
    tracing::info!(device_id = %client.device_id, "client deconectat");
    drop(client);
    drop(tx);
    let _ = writer.await;
}

/// Primul mesaj trebuie să fie `Hello`. Întoarce clientul identificat,
/// sau `None` dacă trebuie închisă conexiunea.
async fn handshake(
    stream: &mut futures_util::stream::SplitStream<WebSocket>,
    tx: &ClientTx,
    state: &AppState,
) -> Option<Client> {
    let first = tokio::time::timeout(HELLO_TIMEOUT, async {
        loop {
            match stream.next().await? {
                Ok(Message::Text(t)) => return Some(t),
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => continue,
            }
        }
    })
    .await
    .ok()??;

    let Ok(ClientMessage::Hello {
        protocol_version,
        device_token,
        name,
    }) = ClientMessage::from_json(&first)
    else {
        send(
            tx,
            ErrorCode::HelloRequired,
            "primul mesaj trebuie să fie Hello",
        );
        return None;
    };

    if protocol_version != PROTOCOL_VERSION {
        send(
            tx,
            ErrorCode::IncompatibleVersion,
            format!(
                "Aplicația ta și serverul au versiuni diferite (protocol {protocol_version}, respectiv {PROTOCOL_VERSION}). Actualizează Natrix, apoi încearcă din nou."
            ),
        );
        return None;
    }

    let name = clean_name(&name);
    let (device_id, token) = match device_token {
        Some(token) => match state.db.authenticate(&token, &name).await {
            Ok(Some(id)) => (id, token),
            Ok(None) => {
                send(
                    tx,
                    ErrorCode::InvalidToken,
                    "dispozitiv necunoscut; șterge token-ul și reconectează-te",
                );
                return None;
            }
            Err(e) => return internal(tx, e),
        },
        None => match state.db.create_device(&name).await {
            Ok(pair) => pair,
            Err(e) => return internal(tx, e),
        },
    };

    let _ = tx.send(ServerMessage::Welcome {
        device_id: device_id.clone(),
        device_token: token,
    });
    Some(Client {
        device_id,
        name,
        conn: next_conn_id(),
        tx: tx.clone(),
        room: None,
    })
}

async fn handle_message(
    msg: ClientMessage,
    received_ms: u64,
    client: &mut Client,
    state: &AppState,
) {
    match msg {
        ClientMessage::Hello { .. } => send(
            &client.tx,
            ErrorCode::HelloRequired,
            "Hello a fost deja trimis",
        ),
        ClientMessage::Ping { client_time_ms } => {
            let _ = client.tx.send(ServerMessage::Pong {
                client_time_ms,
                server_recv_ms: received_ms,
                // Completat de task-ul de scriere chiar înainte de trimitere.
                server_send_ms: received_ms,
            });
        }
        ClientMessage::CreateRoom => {
            if client.room.is_some() {
                return send(
                    &client.tx,
                    ErrorCode::AlreadyInRoom,
                    "Ești deja într-o cameră.",
                );
            }
            match state.registry.create(&client.device_id).await {
                Ok(room) => enter(client, room).await,
                Err(e) => {
                    internal::<()>(&client.tx, e);
                }
            }
        }
        ClientMessage::JoinRoom { code } => {
            let Some(code) = normalize_code(&code) else {
                return send(
                    &client.tx,
                    ErrorCode::InvalidCode,
                    "Codul are 6 caractere: litere și cifre, fără 0, O, 1 și I.",
                );
            };
            // Același cod în care ești deja = reintrare (ex. după reconectare).
            if let Some(current) = &client.room
                && current.code != code
            {
                return send(
                    &client.tx,
                    ErrorCode::AlreadyInRoom,
                    "Ești deja într-o cameră.",
                );
            }
            match state.registry.get(&code) {
                Some(room) => enter(client, room).await,
                None => send(
                    &client.tx,
                    ErrorCode::RoomNotFound,
                    format!(
                        "Nu există camera {code}. Verifică codul; o cameră goală se închide după câteva minute."
                    ),
                ),
            }
        }
        ClientMessage::LeaveRoom => match client.room.take() {
            Some(room) => {
                room.send(RoomCmd::Leave {
                    device_id: client.device_id.clone(),
                    conn: client.conn,
                })
                .await;
            }
            None => send(&client.tx, ErrorCode::NotInRoom, "Nu ești în nicio cameră."),
        },
        // Cererile de redare, de coadă și de voce merg la actorul camerei, care le
        // validează și le aplică în ordine (vezi room/playback.rs).
        msg @ (ClientMessage::RequestPlay { .. }
        | ClientMessage::RequestPause { .. }
        | ClientMessage::RequestResume { .. }
        | ClientMessage::RequestSeek { .. }
        | ClientMessage::RequestSkip { .. }
        | ClientMessage::AddToQueue { .. }
        | ClientMessage::RemoveFromQueue { .. }
        | ClientMessage::MoveInQueue { .. }
        | ClientMessage::SetHostOnly { .. }
        | ClientMessage::Ready { .. }
        | ClientMessage::VoiceJoin
        | ClientMessage::VoiceLeave
        | ClientMessage::SpeakingChanged { .. }
        | ClientMessage::MuteChanged { .. }) => match &client.room {
            Some(room) => {
                room.send(RoomCmd::Request {
                    device_id: client.device_id.clone(),
                    conn: client.conn,
                    msg,
                })
                .await;
            }
            None => send(&client.tx, ErrorCode::NotInRoom, "Nu ești în nicio cameră."),
        },
    }
}

/// Intră în cameră și așteaptă confirmarea actorului.
async fn enter(client: &mut Client, room: RoomHandle) {
    let (joined_tx, joined_rx) = oneshot::channel();
    let sent = room
        .send(RoomCmd::Join {
            device_id: client.device_id.clone(),
            name: client.name.clone(),
            conn: client.conn,
            tx: client.tx.clone(),
            joined: joined_tx,
        })
        .await;
    if sent && joined_rx.await.is_ok() {
        client.room = Some(room);
    } else {
        // Camera s-a închis chiar acum (era goală de 5 minute).
        send(
            &client.tx,
            ErrorCode::RoomNotFound,
            format!("camera {} s-a închis", room.code),
        );
    }
}

fn send(tx: &ClientTx, code: ErrorCode, message: impl Into<String>) {
    let _ = tx.send(ServerMessage::error(code, message));
}

fn internal<T>(tx: &ClientTx, e: impl std::fmt::Display) -> Option<T> {
    tracing::error!("eroare internă: {e}");
    send(
        tx,
        ErrorCode::Internal,
        "Serverul a avut o problemă. Încearcă din nou.",
    );
    None
}

/// Numele afișat: fără spații la capete, maximum 32 de caractere.
fn clean_name(name: &str) -> String {
    let name: String = name.trim().chars().take(MAX_NAME_CHARS).collect();
    if name.is_empty() {
        "Anonim".into()
    } else {
        name
    }
}
