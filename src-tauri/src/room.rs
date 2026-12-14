//! Legătura dintre clientul de rețea (`natrix-net`) și interfață:
//! comenzile pentru camere și transmiterea evenimentelor prin `Channel`.

use crate::AppState;
use crate::settings::Settings;
use natrix_audio::{AudioHandle, VoiceBus};
use natrix_desktop::notice::{MissingWatch, Notice};
use natrix_jam::{LocalStatus, PendingReady, RoomPlayer};
use natrix_net::{ConnectionStatus, NetClient, NetConfig, NetEvent, RoomRequest};
use natrix_protocol::{
    Member, RoomPlayback, ServerMessage, TrackId, TrackInfo, VoiceMember, normalize_code,
};
use natrix_voice::Voice;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, State};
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
    pub queue: Vec<natrix_protocol::QueueItem>,
    pub host_only: bool,
    pub version: u64,
    /// Cine e în vocea camerei.
    pub voice: Vec<VoiceMember>,
}

/// Tot ce ține de rețea în `AppState`.
pub struct NetState {
    /// `Arc` pentru că îl folosesc și redarea comună și firul audio (`Ready`).
    pub client: Arc<Mutex<Option<NetClient>>>,
    pub settings: Arc<Mutex<Settings>>,
    pub settings_path: PathBuf,
    pub room: Arc<Mutex<Option<RoomView>>>,
    pub channel: Arc<Mutex<Option<Channel<NetEvent>>>>,
    /// Piesa încărcată pentru Waiting, al cărei `Prepared` îl așteptăm.
    pub pending_ready: Arc<Mutex<Option<PendingReady>>>,
    /// Vocea (microfon, conexiunea QUIC, redarea prietenilor).
    pub voice: Arc<Voice>,
    /// Ultima stare locală (ce piese lipsesc), pentru interfață.
    pub local: Arc<Mutex<Option<LocalStatus>>>,
    /// Modul economic: cât e activ, interfața nu primește nimic.
    pub low_power: Arc<AtomicBool>,
    /// Camera dintr-un link `natrix://` în care încă n-am ajuns. O ținem minte
    /// până răspunde serverul, ca să supraviețuiască și schimbării adresei lui
    /// (la prima pornire, linkul vine înaintea configurării).
    pending_join: Arc<Mutex<Option<String>>>,
    audio: AudioHandle,
    db_path: PathBuf,
    app: AppHandle,
}

impl NetState {
    pub fn new(
        settings_path: PathBuf,
        audio: AudioHandle,
        db_path: PathBuf,
        app: AppHandle,
        voice_bus: VoiceBus,
        low_power: Arc<AtomicBool>,
    ) -> Self {
        let client = Arc::new(Mutex::new(None));
        let settings = Settings::load(&settings_path);
        let voice = crate::voice::start(voice_bus, &settings, Arc::clone(&client), app.clone());
        Self {
            client,
            voice: Arc::new(voice),
            settings: Arc::new(Mutex::new(settings)),
            settings_path,
            room: Arc::new(Mutex::new(None)),
            channel: Arc::new(Mutex::new(None)),
            pending_ready: Arc::new(Mutex::new(None)),
            local: Arc::default(),
            low_power,
            pending_join: Arc::default(),
            audio,
            db_path,
            app,
        }
    }

    /// Pornește (sau repornește) clientul de rețea, dacă avem un nume.
    /// Trebuie apelată din runtime-ul tokio (comenzi `async` sau `async_runtime::spawn`).
    pub fn start(&self) {
        let settings = self.settings.lock().unwrap().clone();
        let Some(name) = settings.display_name else {
            return; // prima pornire: UI-ul cere întâi numele
        };
        self.voice.set_server_url(settings.server_url.clone());
        let (client, events) = NetClient::connect(NetConfig {
            url: settings.server_url,
            name,
            device_token: settings.device_token,
        });
        client.set_low_power(self.low_power.load(Ordering::Relaxed));
        {
            // Ținem `pending_join` blocat până punem clientul, ca un link venit
            // chiar acum să nu se piardă între cele două (vezi `join_link`).
            let pending = self.pending_join.lock().unwrap();
            if let Some(code) = pending.as_ref() {
                client.join_room(code.clone());
            }
            // Clientul vechi (dacă există) se închide la drop.
            *self.client.lock().unwrap() = Some(client);
        }
        *self.room.lock().unwrap() = None;
        let player = RoomPlayer::new(
            self.audio.clone(),
            self.db_path.clone(),
            Arc::clone(&self.client),
            {
                let app = self.app.clone();
                let local = Arc::clone(&self.local);
                Box::new(move |status: LocalStatus| {
                    *local.lock().unwrap() = Some(status.clone());
                    let _ = app.emit("room://local", status);
                })
            },
            Arc::clone(&self.pending_ready),
        );
        tauri::async_runtime::spawn(forward(
            events,
            Forward {
                channel: Arc::clone(&self.channel),
                room: Arc::clone(&self.room),
                settings: Arc::clone(&self.settings),
                settings_path: self.settings_path.clone(),
                player,
                voice: Arc::clone(&self.voice),
                local: Arc::clone(&self.local),
                low_power: Arc::clone(&self.low_power),
                missing: MissingWatch::default(),
                pending_join: Arc::clone(&self.pending_join),
                app: self.app.clone(),
            },
        ));
        crate::shell::poke(&self.app);
    }

    /// Intră în camera dintr-un link. Fără conexiune (prima pornire, fără nume),
    /// o ținem minte până când `start` creează clientul.
    pub fn join_link(&self, code: String) {
        let mut pending = self.pending_join.lock().unwrap();
        if let Some(c) = self.client.lock().unwrap().as_ref() {
            c.join_room(code.clone());
        }
        *pending = Some(code);
    }

    pub fn save(&self) -> CmdResult<()> {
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
            None => Err("Alege întâi un nume.".into()),
        }
    }
}

/// Ce folosește `forward`.
struct Forward {
    channel: Arc<Mutex<Option<Channel<NetEvent>>>>,
    room: Arc<Mutex<Option<RoomView>>>,
    settings: Arc<Mutex<Settings>>,
    settings_path: PathBuf,
    player: RoomPlayer,
    voice: Arc<Voice>,
    local: Arc<Mutex<Option<LocalStatus>>>,
    low_power: Arc<AtomicBool>,
    missing: MissingWatch,
    pending_join: Arc<Mutex<Option<String>>>,
    app: AppHandle,
}

impl Forward {
    /// Notificările care merită după un mesaj de la server.
    fn notices(&mut self, message: &ServerMessage) {
        if let ServerMessage::MemberJoined { member } = message {
            let name = member.name.clone();
            crate::notify::show(&self.app, &Notice::Joined { name });
        }
        let notice = {
            let room = self.room.lock().unwrap();
            let local = self.local.lock().unwrap();
            let current = room.as_ref().and_then(RoomView::current_item);
            let missing = local.as_ref().map_or(&[][..], |l| &l.missing);
            self.missing.update(
                current.map(|q| (q.id.as_str(), q.track.title.as_str())),
                missing,
            )
        };
        if let Some(n) = notice {
            crate::notify::show(&self.app, &n);
        }
    }
}

/// Preia evenimentele clientului de rețea: actualizează starea camerei,
/// salvează token-ul și le trimite mai departe interfeței.
async fn forward(mut events: UnboundedReceiver<NetEvent>, mut f: Forward) {
    while let Some(event) = events.recv().await {
        match &event {
            NetEvent::Identity { device_token, .. } => {
                let mut s = f.settings.lock().unwrap();
                if s.device_token.as_deref() != Some(device_token) {
                    s.device_token = Some(device_token.clone());
                    if let Err(e) = s.save(&f.settings_path) {
                        tracing::warn!("nu pot salva token-ul: {e}");
                    }
                }
            }
            NetEvent::Server { message } => {
                // Am ajuns într-o cameră sau serverul a refuzat codul.
                if matches!(
                    message,
                    ServerMessage::RoomJoined { .. } | ServerMessage::Error { .. }
                ) {
                    *f.pending_join.lock().unwrap() = None;
                }
                apply(&mut f.room.lock().unwrap(), message);
                f.player.on_server(message);
                f.voice.on_server(message);
                f.notices(message);
                crate::shell::poke(&f.app);
            }
            NetEvent::Status { status } => {
                if status.room.is_none() && f.room.lock().unwrap().take().is_some() {
                    f.player.leave();
                    crate::shell::poke(&f.app);
                }
                f.player.on_status(status);
            }
        }
        // Cât fereastra e ascunsă nu o mai trezim: la revenire își cere singură
        // toată starea (evenimentul `ui://power`).
        if f.low_power.load(Ordering::Relaxed) {
            continue;
        }
        if let Some(ch) = f.channel.lock().unwrap().as_ref() {
            let _ = ch.send(event);
        }
    }
}

impl RoomView {
    /// Elementul de coadă care se redă (sau se încarcă) acum.
    pub fn current_item(&self) -> Option<&natrix_protocol::QueueItem> {
        let id = &self.playback.as_ref()?.queue_item_id;
        self.queue.iter().find(|q| &q.id == id)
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
            queue,
            host_only,
            version,
            voice,
        } => {
            *room = Some(RoomView {
                code: code.clone(),
                members: members.clone(),
                host_id: host_id.clone(),
                playback: playback.clone(),
                queue: queue.clone(),
                host_only: *host_only,
                version: *version,
                voice: voice.clone(),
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
                ServerMessage::VoiceJoined { member } => {
                    r.voice.retain(|v| v.device_id != member.device_id);
                    r.voice.push(member.clone());
                }
                ServerMessage::VoiceLeft { device_id, .. } => {
                    r.voice.retain(|v| &v.device_id != device_id)
                }
                ServerMessage::SpeakingChanged {
                    device_id,
                    speaking,
                } => {
                    if let Some(v) = r.voice.iter_mut().find(|v| &v.device_id == device_id) {
                        v.speaking = *speaking;
                    }
                }
                ServerMessage::MuteChanged { device_id, muted } => {
                    if let Some(v) = r.voice.iter_mut().find(|v| &v.device_id == device_id) {
                        v.muted = *muted;
                    }
                }
                ServerMessage::HostChanged { host_id } => r.host_id = host_id.clone(),
                ServerMessage::PlaybackUpdate { playback, version } => {
                    r.playback = playback.clone();
                    r.version = *version;
                }
                ServerMessage::QueueUpdate { queue, version } => {
                    r.queue = queue.clone();
                    r.version = *version;
                }
                ServerMessage::HostOnlyChanged { host_only, version } => {
                    r.host_only = *host_only;
                    r.version = *version;
                }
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
    /// Arată pașii de la prima pornire.
    needs_setup: bool,
}

#[tauri::command]
pub fn get_profile(state: State<'_, AppState>) -> Profile {
    let s = state.net.settings.lock().unwrap();
    Profile {
        display_name: s.display_name.clone(),
        server_url: s.server_url.clone(),
        needs_setup: s.needs_setup(),
    }
}

/// Pașii de la prima pornire s-au terminat (sau vrea să-i reia).
#[tauri::command]
pub fn set_onboarded(state: State<'_, AppState>, done: bool) -> CmdResult<()> {
    state.net.settings.lock().unwrap().onboarded = Some(done);
    state.net.save()
}

/// Setează numele afișat. La prima setare pornește conexiunea; ulterior
/// clientul se reconectează cu noul nume și revine în cameră.
#[tauri::command]
pub async fn set_display_name(state: State<'_, AppState>, name: String) -> CmdResult<()> {
    let name: String = name.trim().chars().take(32).collect();
    if name.is_empty() {
        return Err("Scrie un nume.".into());
    }
    {
        let mut s = state.net.settings.lock().unwrap();
        // Prima pornire: dacă închide aplicația la jumătate, reia pașii.
        if s.onboarded.is_none() && s.display_name.is_none() {
            s.onboarded = Some(false);
        }
        s.display_name = Some(name.clone());
    }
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
        return Err("Adresa serverului nu e bună: trebuie să înceapă cu ws:// sau wss://.".into());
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
    let code = normalize_code(&code)
        .ok_or("Codul are 6 caractere: litere și cifre, fără 0, O, 1 și I.")?;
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

/// Ce piese din coadă lipsesc la mine (ultima stare anunțată prin `room://local`).
#[tauri::command]
pub fn get_local_status(state: State<'_, AppState>) -> Option<LocalStatus> {
    state.net.local.lock().unwrap().clone()
}

/// UI-ul își dă canalul pe care primește evenimentele de rețea.
#[tauri::command]
pub fn subscribe_room(state: State<'_, AppState>, channel: Channel<NetEvent>) {
    *state.net.channel.lock().unwrap() = Some(channel);
}

// --------------------------------------------------- redarea comună în cameră

/// Trimite o cerere de redare / coadă către cameră.
pub fn room_request(state: &AppState, r: RoomRequest) -> CmdResult<()> {
    if state.net.room.lock().unwrap().is_none() {
        return Err("Nu ești într-o cameră.".into());
    }
    state.net.with_client(|c| c.room_request(r))
}

/// Pornește un element din coadă (sau, fără ID, continuă / pornește prima piesă).
#[tauri::command]
pub fn room_play(state: State<'_, AppState>, queue_item_id: Option<String>) -> CmdResult<()> {
    room_request(&state, RoomRequest::Play(queue_item_id))
}

#[tauri::command]
pub fn room_pause(state: State<'_, AppState>) -> CmdResult<()> {
    room_request(&state, RoomRequest::Pause)
}

#[tauri::command]
pub fn room_resume(state: State<'_, AppState>) -> CmdResult<()> {
    room_request(&state, RoomRequest::Resume)
}

#[tauri::command]
pub fn room_seek(state: State<'_, AppState>, position_ms: u64) -> CmdResult<()> {
    room_request(&state, RoomRequest::Seek(position_ms))
}

#[tauri::command]
pub fn room_skip(state: State<'_, AppState>) -> CmdResult<()> {
    room_request(&state, RoomRequest::Skip)
}

/// Adaugă în coada camerei o piesă din biblioteca mea (după ID-ul ei local).
#[tauri::command]
pub async fn room_add(
    state: State<'_, AppState>,
    track_id: String,
    play_now: bool,
) -> CmdResult<()> {
    let id = TrackId::from_hex(&track_id).map_err(|e| e.to_string())?;
    let t = state
        .library
        .lock()
        .unwrap()
        .track(&id)
        .map_err(|e| e.to_string())?
        .ok_or("Piesa nu mai e în bibliotecă.")?;
    let track = TrackInfo {
        track_id: t.track.id,
        title: t.track.title,
        artist: t.track.artist,
        duration_ms: t.track.duration.as_millis() as u64,
    };
    room_request(&state, RoomRequest::AddToQueue { track, play_now })
}

#[tauri::command]
pub fn room_remove(state: State<'_, AppState>, queue_item_id: String) -> CmdResult<()> {
    room_request(&state, RoomRequest::Remove(queue_item_id))
}

#[tauri::command]
pub fn room_move(
    state: State<'_, AppState>,
    queue_item_id: String,
    to_index: usize,
) -> CmdResult<()> {
    room_request(
        &state,
        RoomRequest::Move {
            queue_item_id,
            to_index,
        },
    )
}

#[tauri::command]
pub fn room_set_host_only(state: State<'_, AppState>, host_only: bool) -> CmdResult<()> {
    room_request(&state, RoomRequest::SetHostOnly(host_only))
}
