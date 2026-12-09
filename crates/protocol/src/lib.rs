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
//! Timpii sunt în milisecunde. `server_time_ms` vine de pe un ceas MONOTON al
//! serverului (pornește de la 0 la lansarea serverului); în Faza 3 clienții
//! își vor estima offset-ul față de el prin Ping/Pong (vezi docs/PLAN.md).

mod code;

pub use code::{CODE_ALPHABET, CODE_LEN, normalize_code};

use serde::{Deserialize, Serialize};

/// Versiunea curentă a protocolului. O creștem la orice schimbare
/// incompatibilă a mesajelor.
pub const PROTOCOL_VERSION: u32 = 1;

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
    JoinRoom { code: String },
    /// Iese din camera curentă.
    LeaveRoom,
    /// Măsurarea RTT-ului; `client_time_ms` e trimis înapoi neschimbat în `Pong`.
    Ping { client_time_ms: u64 },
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
    /// Ai intrat (sau ai revenit) într-o cameră: starea ei completă.
    RoomJoined {
        code: String,
        members: Vec<Member>,
        host_id: DeviceId,
    },
    /// Un membru nou a intrat.
    MemberJoined { member: Member },
    /// Starea unui membru s-a schimbat (de ex. s-a deconectat / a revenit).
    MemberUpdated { member: Member },
    /// Un membru a ieșit sau a fost scos după perioada de grație.
    MemberLeft { device_id: DeviceId },
    /// Host-ul s-a schimbat (cel vechi a plecat).
    HostChanged { host_id: DeviceId },
    /// Confirmare că ai ieșit din cameră.
    RoomLeft,
    /// Răspuns la `Ping`.
    Pong {
        client_time_ms: u64,
        server_time_ms: u64,
    },
    /// Ceva n-a mers; conexiunea rămâne deschisă, cu excepția
    /// `IncompatibleVersion` și `InvalidToken`, după care serverul închide.
    Error { code: ErrorCode, message: String },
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
            json!({"type": "Hello", "protocol_version": 1, "device_token": "secret", "name": "Ana"}),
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
            },
            json!({
                "type": "RoomJoined", "code": "K7MPQ2", "host_id": "d1",
                "members": [{"device_id": "d1", "name": "Ana", "connected": true}]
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
                server_time_ms: 1234,
            },
            json!({"type": "Pong", "client_time_ms": 7, "server_time_ms": 1234}),
        );
        check_server(
            ServerMessage::error(ErrorCode::RoomNotFound, "nu există"),
            json!({"type": "Error", "code": "RoomNotFound", "message": "nu există"}),
        );
    }

    #[test]
    fn mesaj_necunoscut_e_eroare() {
        assert!(ClientMessage::from_json(r#"{"type":"Zbor"}"#).is_err());
        assert!(ClientMessage::from_json("nu e json").is_err());
    }
}
