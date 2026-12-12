//! Protocolul de rețea Natrix (client <-> server).
//!
//! Același crate e folosit de client și de server, deci nu pot ajunge să
//! „vorbească" versiuni diferite ale mesajelor. Ca să prindem totuși un
//! client vechi conectat la un server nou (sau invers), primul mesaj
//! (`Hello`) poartă [`PROTOCOL_VERSION`], iar serverul refuză versiunile
//! diferite.
//!
//! `#[serde(tag = "type")]` produce JSON de forma
//! `{"type": "JoinRoom", "code": "K7MPQ2"}`, ușor de citit și de depanat.
//!
//! Timpii sunt în milisecunde. Timpii serverului (`server_*_ms`, `at_server_ms`)
//! vin de pe un ceas MONOTON al serverului (pornește de la 0 la lansarea lui).
//! Fiecare client își estimează offset-ul față de acest ceas prin Ping/Pong
//! (vezi `natrix-sync` și docs/PLAN.md).

mod code;
pub mod voice;

pub use code::{CODE_ALPHABET, CODE_LEN, normalize_code};

pub use natrix_core::TrackId;
use serde::{Deserialize, Serialize};

/// Versiunea curentă a protocolului. O creștem la orice schimbare
/// incompatibilă a mesajelor.
///
/// - 1: camere și membri (Faza 2)
/// - 2: `Pong` cu ambele timestamp-uri ale serverului, `RoomPlayback` (Faza 3A)
/// - 3: coada comună, cereri de redare cu `version`, starea Waiting (Faza 3B)
/// - 4: voce: VoiceJoin/Leave/Token, cine vorbește, cine e pe mut (Faza 5A)
pub const PROTOCOL_VERSION: u32 = 4;

/// Identificatorul public al unui dispozitiv (îl văd ceilalți membri).
pub type DeviceId = String;

/// Mesaje trimise de client către server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ClientMessage {
    /// Primul mesaj pe orice conexiune.
    ///
    /// `device_token` e secretul anonim primit de la server la prima
    /// conectare (în `Welcome`) și salvat local; `None` = dispozitiv nou.
    Hello {
        protocol_version: u32,
        device_token: Option<String>,
        name: String,
    },
    /// Creează o cameră nouă; cine o creează devine host.
    CreateRoom,
    /// Intră într-o cameră existentă după cod (ex. "K7MPQ2").
    JoinRoom {
        code: String,
    },
    /// Iese din camera curentă.
    LeaveRoom,
    /// Măsurarea RTT-ului; `client_time_ms` e trimis înapoi neschimbat în `Pong`.
    Ping {
        client_time_ms: u64,
    },

    // ---- Cereri de redare și de coadă ----
    //
    // Fiecare cerere poartă `version`: versiunea stării camerei pe care o
    // vede clientul. Serverul o respinge (`StaleVersion`) dacă între timp
    // starea s-a schimbat: așa două click-uri simultane nu se calcă.
    /// Pornește o piesă din coadă de la început (`queue_item_id`), sau, fără
    /// ID, continuă din pauză / pornește prima piesă din coadă.
    RequestPlay {
        version: u64,
        queue_item_id: Option<String>,
    },
    RequestPause {
        version: u64,
    },
    RequestResume {
        version: u64,
    },
    RequestSeek {
        version: u64,
        position_ms: u64,
    },
    /// Trece la următoarea piesă din coadă.
    RequestSkip {
        version: u64,
    },
    /// Adaugă o piesă la finalul cozii; cu `play_now` o și pornește.
    AddToQueue {
        version: u64,
        track: TrackInfo,
        play_now: bool,
    },
    RemoveFromQueue {
        version: u64,
        queue_item_id: String,
    },
    /// Mută o piesă pe poziția `to_index` (0 = prima).
    MoveInQueue {
        version: u64,
        queue_item_id: String,
        to_index: usize,
    },
    /// Doar host-ul: „Doar eu controlez redarea".
    SetHostOnly {
        version: u64,
        host_only: bool,
    },
    /// Răspunsul la starea Waiting: piesa e găsită și încărcată (`found`),
    /// sau lipsește din biblioteca mea.
    Ready {
        queue_item_id: String,
        found: bool,
    },

    // ---- Voce ----
    //
    // Pe WebSocket circulă doar semnalizarea; sunetul merge separat, prin
    // datagrame QUIC (vezi modulul `voice`).
    /// Vreau să intru în vocea camerei. Răspuns: `VoiceToken`. Retrimis
    /// după o cădere a conexiunii de voce (cere un token nou).
    VoiceJoin,
    /// Ies din voce (rămân în cameră).
    VoiceLeave,
    /// Am început / am terminat de vorbit (pentru indicatorul din listă).
    SpeakingChanged {
        speaking: bool,
    },
    /// Mi-am oprit / pornit microfonul.
    MuteChanged {
        muted: bool,
    },
}

/// Ce știe toată lumea despre o piesă din coadă. Fișierul NU circulă:
/// fiecare o caută în biblioteca proprie (întâi după hash, apoi după
/// titlu + artist + durată).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackInfo {
    pub track_id: TrackId,
    pub title: String,
    pub artist: Option<String>,
    pub duration_ms: u64,
}

/// Un element din coada comună.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueItem {
    /// ID unic al elementului (aceeași piesă poate fi de două ori în coadă).
    pub id: String,
    pub track: TrackInfo,
    pub added_by: DeviceId,
}

/// Un membru al camerei, așa cum îl văd ceilalți.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub device_id: DeviceId,
    pub name: String,
    /// `false` cât timp membrul e deconectat, dar încă în perioada de grație
    /// (are 60 s să revină înainte să fie scos din cameră).
    pub connected: bool,
}

/// Un membru aflat în vocea camerei.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceMember {
    pub device_id: DeviceId,
    /// ID-ul scurt din pachetele de voce (dat de server la fiecare intrare).
    pub speaker_id: u16,
    pub muted: bool,
    pub speaking: bool,
}

/// „Ancora de timp" a camerei: tot ce trebuie ca să știi ce se aude ACUM.
///
/// În loc să trimitem poziția de redare încontinuu, trimitem o singură dată
/// un punct de referință: „piesa X era la poziția P exact la momentul T de
/// pe ceasul serverului". De acolo, oricine calculează singur poziția curentă:
///
/// ```text
/// poziție_acum = position_ms + (server_acum − at_server_ms)   (dacă nu e pauză)
/// ```
///
/// Orice Play/Pauză/Seek/Skip înlocuiește ancora (și crește `version`).
/// Cine intră târziu primește ancora în `RoomJoined` și pornește direct de
/// unde trebuie, fără logică specială. Vezi `natrix_sync::current_position`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomPlayback {
    /// Piesa (hash-ul conținutului audio; fiecare o are local).
    pub track_id: TrackId,
    /// Elementul din coada comună (aceeași piesă poate apărea de două ori).
    pub queue_item_id: String,
    /// Poziția în piesă la momentul `at_server_ms`.
    pub position_ms: u64,
    /// Momentul ancorei, pe ceasul serverului. Poate fi în viitor: așa
    /// programează serverul o pornire simultană pentru toți.
    pub at_server_ms: u64,
    /// În pauză, poziția rămâne `position_ms`.
    pub paused: bool,
    /// Starea „Waiting": serverul așteaptă ca membrii să încarce piesa
    /// (`Ready`). Între timp redarea stă (ca în pauză).
    pub waiting: bool,
    /// Crește la fiecare schimbare; clientul ignoră ancore mai vechi.
    pub version: u64,
}

/// Coduri de eroare stabile, pe care clientul le poate trata programatic
/// (mesajul text e doar pentru oameni).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorCode {
    /// `protocol_version` diferit de al serverului.
    IncompatibleVersion,
    /// Primul mesaj nu a fost `Hello`, sau `Hello` a fost trimis de două ori.
    HelloRequired,
    /// `device_token` necunoscut.
    InvalidToken,
    /// Codul nu are formatul corect (6 caractere din alfabetul permis).
    InvalidCode,
    /// Nu există o cameră cu acest cod.
    RoomNotFound,
    /// Ești deja într-o cameră (ieși întâi).
    AlreadyInRoom,
    /// Comanda cere să fii într-o cameră.
    NotInRoom,
    /// Cererea se baza pe o stare veche a camerei (altcineva a schimbat-o
    /// între timp). Clientul are deja starea nouă și poate reîncerca.
    StaleVersion,
    /// Doar host-ul poate face asta („Doar eu controlez redarea").
    NotAllowed,
    /// Elementul de coadă nu există (sau cererea nu are sens acum).
    InvalidRequest,
    /// Serverul rulează fără releul de voce.
    VoiceUnavailable,
    /// Mesaj JSON invalid sau necunoscut.
    BadMessage,
    /// Eroare internă a serverului.
    Internal,
}

/// Mesaje trimise de server către client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ServerMessage {
    /// Răspuns la `Hello`. Clientul salvează `device_token` (e același cu
    /// cel trimis, sau unul nou pentru dispozitive noi).
    Welcome {
        device_id: DeviceId,
        device_token: String,
    },
    /// Ai intrat (sau ai revenit) într-o cameră: starea ei completă,
    /// inclusiv coada și ancora de redare (`None` = nu se redă nimic încă).
    RoomJoined {
        code: String,
        members: Vec<Member>,
        host_id: DeviceId,
        queue: Vec<QueueItem>,
        playback: Option<RoomPlayback>,
        host_only: bool,
        version: u64,
        /// Cine e în vocea camerei.
        voice: Vec<VoiceMember>,
    },
    /// Cum te conectezi la releul de voce (doar ție, după `VoiceJoin`).
    VoiceToken {
        /// Secret de unică folosință, valabil câteva secunde.
        token: String,
        /// Portul UDP al releului (pe aceeași adresă ca WebSocket-ul).
        port: u16,
        /// SHA-256 (hex) al certificatului self-signed: clientul acceptă
        /// doar serverul care are exact acest certificat.
        fingerprint: String,
        speaker_id: u16,
    },
    /// Cineva a intrat în voce (sau a revenit, cu alt `speaker_id`).
    VoiceJoined {
        member: VoiceMember,
    },
    /// Cineva a ieșit din voce.
    VoiceLeft {
        device_id: DeviceId,
        speaker_id: u16,
    },
    SpeakingChanged {
        device_id: DeviceId,
        speaking: bool,
    },
    MuteChanged {
        device_id: DeviceId,
        muted: bool,
    },
    /// Ancora de redare s-a schimbat (Play/Pauză/Seek/Skip/Waiting).
    PlaybackUpdate {
        playback: Option<RoomPlayback>,
        version: u64,
    },
    /// Coada s-a schimbat.
    QueueUpdate {
        queue: Vec<QueueItem>,
        version: u64,
    },
    /// Comutatorul „Doar host-ul controlează redarea" s-a schimbat.
    HostOnlyChanged {
        host_only: bool,
        version: u64,
    },
    /// Cine a încărcat piesa curentă (`ready`) și cui îi lipsește (`missing`).
    /// La finalul așteptării, cine nu e în niciuna din liste n-a răspuns la timp.
    ReadyStatus {
        queue_item_id: String,
        ready: Vec<DeviceId>,
        missing: Vec<DeviceId>,
    },
    /// Un membru nou a intrat.
    MemberJoined {
        member: Member,
    },
    /// Starea unui membru s-a schimbat (de ex. s-a deconectat / a revenit).
    MemberUpdated {
        member: Member,
    },
    /// Un membru a ieșit sau a fost scos după perioada de grație.
    MemberLeft {
        device_id: DeviceId,
    },
    /// Host-ul s-a schimbat (cel vechi a plecat).
    HostChanged {
        host_id: DeviceId,
    },
    /// Confirmare că ai ieșit din cameră.
    RoomLeft,
    /// Răspuns la `Ping`, cu cele 4 momente ale schimbului în stil NTP:
    /// `client_time_ms` (t0, trimis de client și întors neschimbat),
    /// `server_recv_ms` (t1, când a sosit Ping-ul la server) și
    /// `server_send_ms` (t2, când a plecat Pong-ul). Al patrulea (t3) e
    /// momentul în care clientul primește Pong-ul.
    Pong {
        client_time_ms: u64,
        server_recv_ms: u64,
        server_send_ms: u64,
    },
    /// Ceva n-a mers; conexiunea rămâne deschisă, cu excepția
    /// `IncompatibleVersion` și `InvalidToken`, după care serverul închide.
    Error {
        code: ErrorCode,
        message: String,
    },
}

impl ClientMessage {
    /// Serializează în JSON (pentru WebSocket).
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("ClientMessage se serializează mereu")
    }
    /// Deserializează din JSON.
    pub fn from_json(s: &str) -> serde_json::Result<Self> {
        serde_json::from_str(s)
    }
}

impl ServerMessage {
    /// Serializează în JSON (pentru WebSocket).
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("ServerMessage se serializează mereu")
    }
    /// Deserializează din JSON.
    pub fn from_json(s: &str) -> serde_json::Result<Self> {
        serde_json::from_str(s)
    }

    /// Scurtătură pentru mesajele de eroare.
    pub fn error(code: ErrorCode, message: impl Into<String>) -> Self {
        Self::Error {
            code,
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// Verifică forma JSON exactă și că mesajul se poate citi înapoi.
    fn check_client(msg: ClientMessage, expected: Value) {
        let json = msg.to_json();
        assert_eq!(serde_json::from_str::<Value>(&json).unwrap(), expected);
        assert_eq!(ClientMessage::from_json(&json).unwrap(), msg);
    }

    fn check_server(msg: ServerMessage, expected: Value) {
        let json = msg.to_json();
        assert_eq!(serde_json::from_str::<Value>(&json).unwrap(), expected);
        assert_eq!(ServerMessage::from_json(&json).unwrap(), msg);
    }

    fn ana() -> Member {
        Member {
            device_id: "d1".into(),
            name: "Ana".into(),
            connected: true,
        }
    }

    #[test]
    fn hello() {
        check_client(
            ClientMessage::Hello {
                protocol_version: PROTOCOL_VERSION,
                device_token: Some("secret".into()),
                name: "Ana".into(),
            },
            json!({"type": "Hello", "protocol_version": 4, "device_token": "secret", "name": "Ana"}),
        );
        check_client(
            ClientMessage::Hello {
                protocol_version: 1,
                device_token: None,
                name: "Ana".into(),
            },
            json!({"type": "Hello", "protocol_version": 1, "device_token": null, "name": "Ana"}),
        );
    }

    #[test]
    fn create_join_leave_ping() {
        check_client(ClientMessage::CreateRoom, json!({"type": "CreateRoom"}));
        check_client(
            ClientMessage::JoinRoom {
                code: "K7MPQ2".into(),
            },
            json!({"type": "JoinRoom", "code": "K7MPQ2"}),
        );
        check_client(ClientMessage::LeaveRoom, json!({"type": "LeaveRoom"}));
        check_client(
            ClientMessage::Ping { client_time_ms: 7 },
            json!({"type": "Ping", "client_time_ms": 7}),
        );
    }

    #[test]
    fn welcome_si_room_joined() {
        check_server(
            ServerMessage::Welcome {
                device_id: "d1".into(),
                device_token: "secret".into(),
            },
            json!({"type": "Welcome", "device_id": "d1", "device_token": "secret"}),
        );
        check_server(
            ServerMessage::RoomJoined {
                code: "K7MPQ2".into(),
                members: vec![ana()],
                host_id: "d1".into(),
                queue: vec![],
                playback: None,
                host_only: false,
                version: 0,
                voice: vec![],
            },
            json!({
                "type": "RoomJoined", "code": "K7MPQ2", "host_id": "d1",
                "members": [{"device_id": "d1", "name": "Ana", "connected": true}],
                "queue": [], "playback": null, "host_only": false, "version": 0, "voice": []
            }),
        );
        let id = TrackId::from_content(b"piesa");
        check_server(
            ServerMessage::RoomJoined {
                code: "K7MPQ2".into(),
                members: vec![],
                host_id: "d1".into(),
                queue: vec![],
                playback: Some(RoomPlayback {
                    track_id: id,
                    queue_item_id: "q1".into(),
                    position_ms: 1500,
                    at_server_ms: 42_000,
                    paused: false,
                    waiting: false,
                    version: 3,
                }),
                host_only: true,
                version: 3,
                voice: vec![VoiceMember {
                    device_id: "d1".into(),
                    speaker_id: 5,
                    muted: false,
                    speaking: true,
                }],
            },
            json!({
                "type": "RoomJoined", "code": "K7MPQ2", "host_id": "d1", "members": [],
                "queue": [],
                "playback": {
                    "track_id": id.to_hex(), "queue_item_id": "q1", "position_ms": 1500,
                    "at_server_ms": 42000, "paused": false, "waiting": false, "version": 3
                },
                "host_only": true, "version": 3,
                "voice": [{"device_id": "d1", "speaker_id": 5, "muted": false, "speaking": true}]
            }),
        );
    }

    #[test]
    fn evenimente_membri() {
        check_server(
            ServerMessage::MemberJoined { member: ana() },
            json!({"type": "MemberJoined", "member": {"device_id": "d1", "name": "Ana", "connected": true}}),
        );
        check_server(
            ServerMessage::MemberUpdated {
                member: Member {
                    connected: false,
                    ..ana()
                },
            },
            json!({"type": "MemberUpdated", "member": {"device_id": "d1", "name": "Ana", "connected": false}}),
        );
        check_server(
            ServerMessage::MemberLeft {
                device_id: "d1".into(),
            },
            json!({"type": "MemberLeft", "device_id": "d1"}),
        );
        check_server(
            ServerMessage::HostChanged {
                host_id: "d2".into(),
            },
            json!({"type": "HostChanged", "host_id": "d2"}),
        );
        check_server(ServerMessage::RoomLeft, json!({"type": "RoomLeft"}));
    }

    #[test]
    fn pong_si_error() {
        check_server(
            ServerMessage::Pong {
                client_time_ms: 7,
                server_recv_ms: 1234,
                server_send_ms: 1235,
            },
            json!({"type": "Pong", "client_time_ms": 7, "server_recv_ms": 1234, "server_send_ms": 1235}),
        );
        check_server(
            ServerMessage::error(ErrorCode::RoomNotFound, "nu există"),
            json!({"type": "Error", "code": "RoomNotFound", "message": "nu există"}),
        );
    }

    fn track() -> TrackInfo {
        TrackInfo {
            track_id: TrackId::from_content(b"piesa"),
            title: "Doina".into(),
            artist: Some("Ana".into()),
            duration_ms: 180_000,
        }
    }

    #[test]
    fn cereri_de_redare() {
        check_client(
            ClientMessage::RequestPlay {
                version: 4,
                queue_item_id: Some("q1".into()),
            },
            json!({"type": "RequestPlay", "version": 4, "queue_item_id": "q1"}),
        );
        check_client(
            ClientMessage::RequestPause { version: 4 },
            json!({"type": "RequestPause", "version": 4}),
        );
        check_client(
            ClientMessage::RequestResume { version: 4 },
            json!({"type": "RequestResume", "version": 4}),
        );
        check_client(
            ClientMessage::RequestSeek {
                version: 4,
                position_ms: 60_000,
            },
            json!({"type": "RequestSeek", "version": 4, "position_ms": 60000}),
        );
        check_client(
            ClientMessage::RequestSkip { version: 4 },
            json!({"type": "RequestSkip", "version": 4}),
        );
        check_client(
            ClientMessage::SetHostOnly {
                version: 4,
                host_only: true,
            },
            json!({"type": "SetHostOnly", "version": 4, "host_only": true}),
        );
        check_client(
            ClientMessage::Ready {
                queue_item_id: "q1".into(),
                found: false,
            },
            json!({"type": "Ready", "queue_item_id": "q1", "found": false}),
        );
    }

    #[test]
    fn cereri_de_coada() {
        let t = track();
        check_client(
            ClientMessage::AddToQueue {
                version: 1,
                track: t.clone(),
                play_now: true,
            },
            json!({"type": "AddToQueue", "version": 1, "play_now": true, "track": {
                "track_id": t.track_id.to_hex(), "title": "Doina", "artist": "Ana", "duration_ms": 180000
            }}),
        );
        check_client(
            ClientMessage::RemoveFromQueue {
                version: 2,
                queue_item_id: "q1".into(),
            },
            json!({"type": "RemoveFromQueue", "version": 2, "queue_item_id": "q1"}),
        );
        check_client(
            ClientMessage::MoveInQueue {
                version: 3,
                queue_item_id: "q1".into(),
                to_index: 0,
            },
            json!({"type": "MoveInQueue", "version": 3, "queue_item_id": "q1", "to_index": 0}),
        );
    }

    #[test]
    fn actualizari_de_la_server() {
        let item = QueueItem {
            id: "q1".into(),
            track: track(),
            added_by: "d1".into(),
        };
        let json = ServerMessage::QueueUpdate {
            queue: vec![item.clone()],
            version: 5,
        }
        .to_json();
        assert_eq!(
            ServerMessage::from_json(&json).unwrap(),
            ServerMessage::QueueUpdate {
                queue: vec![item],
                version: 5
            }
        );
        check_server(
            ServerMessage::PlaybackUpdate {
                playback: None,
                version: 6,
            },
            json!({"type": "PlaybackUpdate", "playback": null, "version": 6}),
        );
        check_server(
            ServerMessage::HostOnlyChanged {
                host_only: true,
                version: 7,
            },
            json!({"type": "HostOnlyChanged", "host_only": true, "version": 7}),
        );
        check_server(
            ServerMessage::ReadyStatus {
                queue_item_id: "q1".into(),
                ready: vec!["d1".into()],
                missing: vec!["d2".into()],
            },
            json!({"type": "ReadyStatus", "queue_item_id": "q1", "ready": ["d1"], "missing": ["d2"]}),
        );
        check_server(
            ServerMessage::error(ErrorCode::StaleVersion, "x"),
            json!({"type": "Error", "code": "StaleVersion", "message": "x"}),
        );
    }

    #[test]
    fn mesaje_de_voce() {
        check_client(ClientMessage::VoiceJoin, json!({"type": "VoiceJoin"}));
        check_client(ClientMessage::VoiceLeave, json!({"type": "VoiceLeave"}));
        check_client(
            ClientMessage::SpeakingChanged { speaking: true },
            json!({"type": "SpeakingChanged", "speaking": true}),
        );
        check_client(
            ClientMessage::MuteChanged { muted: true },
            json!({"type": "MuteChanged", "muted": true}),
        );
        check_server(
            ServerMessage::VoiceToken {
                token: "abc".into(),
                port: 8090,
                fingerprint: "ff00".into(),
                speaker_id: 3,
            },
            json!({"type": "VoiceToken", "token": "abc", "port": 8090, "fingerprint": "ff00", "speaker_id": 3}),
        );
        check_server(
            ServerMessage::VoiceJoined {
                member: VoiceMember {
                    device_id: "d1".into(),
                    speaker_id: 3,
                    muted: false,
                    speaking: false,
                },
            },
            json!({"type": "VoiceJoined", "member": {"device_id": "d1", "speaker_id": 3, "muted": false, "speaking": false}}),
        );
        check_server(
            ServerMessage::VoiceLeft {
                device_id: "d1".into(),
                speaker_id: 3,
            },
            json!({"type": "VoiceLeft", "device_id": "d1", "speaker_id": 3}),
        );
        check_server(
            ServerMessage::SpeakingChanged {
                device_id: "d1".into(),
                speaking: true,
            },
            json!({"type": "SpeakingChanged", "device_id": "d1", "speaking": true}),
        );
        check_server(
            ServerMessage::MuteChanged {
                device_id: "d1".into(),
                muted: true,
            },
            json!({"type": "MuteChanged", "device_id": "d1", "muted": true}),
        );
    }

    #[test]
    fn mesaj_necunoscut_e_eroare() {
        assert!(ClientMessage::from_json(r#"{"type":"Zbor"}"#).is_err());
        assert!(ClientMessage::from_json("nu e json").is_err());
    }
}
