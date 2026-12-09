//! Protocolul de rețea Canario (client <-> server).
//!
//! Același crate e folosit de client și de server, deci nu pot ajunge să
//! „vorbească" versiuni diferite ale mesajelor.
//!
//! `#[serde(tag = "type")]` produce JSON de forma
//! `{"type": "Play", "track_id": "...", ...}`, ușor de citit și de depanat.
//!
//! Timpii sunt în milisecunde pe CEASUL SERVERULUI; fiecare client își
//! estimează offset-ul față de el prin Ping/Pong (vezi docs/PLAN.md, SyncPlay).

use canario_core::TrackId;
use serde::{Deserialize, Serialize};

/// Mesaje trimise de client către server (intenții).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ClientMessage {
    /// Intră într-o cameră pe baza codului de invitație.
    JoinRoom { room_code: String, name: String },
    /// Cere redarea unei piese de la o anumită poziție.
    Play { track_id: TrackId, position_ms: u64 },
    /// Cere pauză.
    Pause,
    /// Cere trecerea la piesa următoare.
    Skip,
    /// Ping pentru sincronizarea ceasului; `client_ms` = t0 (ceas monoton local).
    Ping { client_ms: u64 },
}

/// Mesaje trimise de server către client (comenzi autoritare).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ServerMessage {
    /// Confirmă intrarea în cameră.
    Joined {
        room_code: String,
        member_id: String,
    },
    /// Pornește piesa `track_id` de la `position_ms` exact la momentul
    /// `at_server_ms` (în ora serverului) – toți clienții simultan.
    Play {
        track_id: TrackId,
        position_ms: u64,
        at_server_ms: u64,
    },
    /// Pune pauză la `at_server_ms`, la poziția `position_ms`.
    Pause { position_ms: u64, at_server_ms: u64 },
    /// Răspuns la Ping: `client_ms` = t0 trimis înapoi,
    /// `server_recv_ms` = t1, `server_send_ms` = t2.
    Pong {
        client_ms: u64,
        server_recv_ms: u64,
        server_send_ms: u64,
    },
}

impl ClientMessage {
    /// Serializează în JSON (pentru WebSocket).
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }
    /// Deserializează din JSON.
    pub fn from_json(s: &str) -> serde_json::Result<Self> {
        serde_json::from_str(s)
    }
}

impl ServerMessage {
    /// Serializează în JSON (pentru WebSocket).
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }
    /// Deserializează din JSON.
    pub fn from_json(s: &str) -> serde_json::Result<Self> {
        serde_json::from_str(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_message_are_tag_type() {
        let json = ClientMessage::Pause.to_json().unwrap();
        assert_eq!(json, r#"{"type":"Pause"}"#);
    }

    #[test]
    fn server_play_dus_intors() {
        let msg = ServerMessage::Play {
            track_id: TrackId::from_content(b"piesa"),
            position_ms: 1_500,
            at_server_ms: 42_000,
        };
        let json = msg.to_json().unwrap();
        assert!(json.contains(r#""type":"Play""#));
        assert!(json.contains(r#""at_server_ms":42000"#));
        assert_eq!(ServerMessage::from_json(&json).unwrap(), msg);
    }

    #[test]
    fn ping_din_json_scris_de_mana() {
        let msg = ClientMessage::from_json(r#"{"type":"Ping","client_ms":7}"#).unwrap();
        assert_eq!(msg, ClientMessage::Ping { client_ms: 7 });
    }
}
