//! Legătura dintre clientul de rețea (`natrix-net`) și interfață:
//! comenzile pentru camere și transmiterea evenimentelor prin `Channel`.

use crate::AppState;
use crate::settings::Settings;
use natrix_net::{ConnectionStatus, NetClient, NetConfig, NetEvent};
use natrix_protocol::{Member, RoomPlayback, ServerMessage, normalize_code};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::State;
use tauri::ipc::Channel;
use tokio::sync::mpsc::UnboundedReceiver;

type CmdResult<T> = Result<T, String>;

/// Starea camerei curente, ținută în Rust ca UI-ul să o poată cere oricând
/// (de ex. după ce fereastra se reîncarcă).
#[derive(Debug, Clone, Serialize)]
pub struct RoomView {
    pub code: String,
    pub members: Vec<Member>,
    pub host_id: String,
    /// Ancora de redare a camerei (`None` = nu se redă nimic).
    pub playback: Option<RoomPlayback>,
}

/// Tot ce ține de rețea în `AppState`.
pub struct NetState {
    pub client: Mutex<Option<NetClient>>,
    pub settings: Arc<Mutex<Settings>>,
    pub settings_path: PathBuf,
    pub room: Arc<Mutex<Option<RoomView>>>,
    pub channel: Arc<Mutex<Option<Channel<NetEvent>>>>,
}

impl NetState {
    pub fn new(settings_path: PathBuf) -> Self {
        Self {
            client: Mutex::new(None),
            settings: Arc::new(Mutex::new(Settings::load(&settings_path))),
            settings_path,
            room: Arc::new(Mutex::new(None)),
            channel: Arc::new(Mutex::new(None)),
        }
    }

    /// Pornește (sau repornește) clientul de rețea, dacă avem un nume.
    /// Trebuie apelată din runtime-ul tokio (comenzi `async` sau `async_runtime::spawn`).
    pub fn start(&self) {
        let settings = self.settings.lock().unwrap().clone();
        let Some(name) = settings.display_name else {
            return; // prima pornire: UI-ul cere întâi numele
        };
        let (client, events) = NetClient::connect(NetConfig {
            url: settings.server_url,
            name,
            device_token: settings.device_token,
        });
        // Clientul vechi (dacă există) se închide la drop.
        *self.client.lock().unwrap() = Some(client);
        *self.room.lock().unwrap() = None;
        tauri::async_runtime::spawn(forward(
            events,
            Arc::clone(&self.channel),
            Arc::clone(&self.room),
            Arc::clone(&self.settings),
            self.settings_path.clone(),
        ));
    }

    fn save(&self) -> CmdResult<()> {
        self.settings
            .lock()
            .unwrap()
            .save(&self.settings_path)
            .map_err(|e| format!("nu pot salva setările: {e}"))
    }

    fn with_client(&self, f: impl FnOnce(&NetClient)) -> CmdResult<()> {
        match self.client.lock().unwrap().as_ref() {
            Some(c) => {
                f(c);
                Ok(())
            }
            None => Err("alege întâi un nume afișat".into()),
        }
    }
}

/// Preia evenimentele clientului de rețea: actualizează starea camerei,
/// salvează token-ul și le trimite mai departe interfeței.
async fn forward(
    mut events: UnboundedReceiver<NetEvent>,
    channel: Arc<Mutex<Option<Channel<NetEvent>>>>,
    room: Arc<Mutex<Option<RoomView>>>,
    settings: Arc<Mutex<Settings>>,
    settings_path: PathBuf,
) {
    while let Some(event) = events.recv().await {
        match &event {
            NetEvent::Identity { device_token, .. } => {
                let mut s = settings.lock().unwrap();
                if s.device_token.as_deref() != Some(device_token) {
                    s.device_token = Some(device_token.clone());
                    if let Err(e) = s.save(&settings_path) {
                        tracing::warn!("nu pot salva token-ul: {e}");
                    }
                }
            }
            NetEvent::Server { message } => apply(&mut room.lock().unwrap(), message),
            NetEvent::Status { status } => {
                if status.room.is_none() {
                    *room.lock().unwrap() = None;
                }
            }
        }
        if let Some(ch) = channel.lock().unwrap().as_ref() {
            let _ = ch.send(event);
        }
    }
}

/// Aplică un mesaj de la server peste starea camerei.
fn apply(room: &mut Option<RoomView>, msg: &ServerMessage) {
    match msg {
        ServerMessage::RoomJoined {
            code,
            members,
            host_id,
            playback,
        } => {
            *room = Some(RoomView {
                code: code.clone(),
                members: members.clone(),
                host_id: host_id.clone(),
                playback: playback.clone(),
            })
        }
        ServerMessage::RoomLeft => *room = None,
        _ => {
            let Some(r) = room.as_mut() else { return };
            match msg {
                ServerMessage::MemberJoined { member } => r.members.push(member.clone()),
                ServerMessage::MemberUpdated { member } => {
                    if let Some(m) = r
                        .members
                        .iter_mut()
                        .find(|m| m.device_id == member.device_id)
                    {
                        *m = member.clone();
                    }
                }
                ServerMessage::MemberLeft { device_id } => {
                    r.members.retain(|m| &m.device_id != device_id)
                }
                ServerMessage::HostChanged { host_id } => r.host_id = host_id.clone(),
                _ => {}
            }
        }
    }
}

// ------------------------------------------------------------------ comenzi

/// Profilul local, pentru UI.
#[derive(Serialize)]
pub struct Profile {
    display_name: Option<String>,
    server_url: String,
}

#[tauri::command]
pub fn get_profile(state: State<'_, AppState>) -> Profile {
    let s = state.net.settings.lock().unwrap();
    Profile {
        display_name: s.display_name.clone(),
        server_url: s.server_url.clone(),
    }
}

/// Setează numele afișat. La prima setare pornește conexiunea; ulterior
/// clientul se reconectează cu noul nume și revine în cameră.
#[tauri::command]
pub async fn set_display_name(state: State<'_, AppState>, name: String) -> CmdResult<()> {
    let name: String = name.trim().chars().take(32).collect();
    if name.is_empty() {
        return Err("numele nu poate fi gol".into());
    }
    state.net.settings.lock().unwrap().display_name = Some(name.clone());
    state.net.save()?;
    let running = state.net.client.lock().unwrap().is_some();
    if running {
        state.net.with_client(|c| c.set_name(name))
    } else {
        state.net.start();
        Ok(())
    }
}

/// Schimbă adresa serverului (repornește conexiunea).
#[tauri::command]
pub async fn set_server_url(state: State<'_, AppState>, url: String) -> CmdResult<()> {
    let url = url.trim().to_string();
    if !(url.starts_with("ws://") || url.starts_with("wss://")) {
        return Err("adresa trebuie să înceapă cu ws:// sau wss://".into());
    }
    state.net.settings.lock().unwrap().server_url = url;
    state.net.save()?;
    state.net.start();
    Ok(())
}

#[tauri::command]
pub fn create_room(state: State<'_, AppState>) -> CmdResult<()> {
    state.net.with_client(|c| c.create_room())
}

#[tauri::command]
pub fn join_room(state: State<'_, AppState>, code: String) -> CmdResult<()> {
    let code =
        normalize_code(&code).ok_or("codul are 6 caractere (litere și cifre, fără 0/O și 1/I)")?;
    state.net.with_client(|c| c.join_room(code))
}

#[tauri::command]
pub fn leave_room(state: State<'_, AppState>) -> CmdResult<()> {
    state.net.with_client(|c| c.leave_room())
}

/// Starea conexiunii; `None` dacă nu e pornită (încă fără nume).
#[tauri::command]
pub fn get_connection_status(state: State<'_, AppState>) -> Option<ConnectionStatus> {
    state
        .net
        .client
        .lock()
        .unwrap()
        .as_ref()
        .map(NetClient::status)
}

/// Camera curentă, dacă există.
#[tauri::command]
pub fn get_room(state: State<'_, AppState>) -> Option<RoomView> {
    state.net.room.lock().unwrap().clone()
}

/// UI-ul își dă canalul pe care primește evenimentele de rețea.
#[tauri::command]
pub fn subscribe_room(state: State<'_, AppState>, channel: Channel<NetEvent>) {
    *state.net.channel.lock().unwrap() = Some(channel);
}
