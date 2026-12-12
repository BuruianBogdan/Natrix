//! Pachetul de voce: ce circulă în datagramele QUIC, separat de WebSocket.
//!
//! ```text
//! ┌──────────────┬──────────────┬───────────────────┬──────────────┐
//! │ vorbitor u16 │ secvență u16 │ timestamp u32     │ payload Opus │
//! └──────────────┴──────────────┴───────────────────┴──────────────┘
//!   8 octeți de antet (big-endian) + ~60–80 octeți pentru 20 ms de voce
//! ```
//!
//! - **vorbitorul** îl scrie SERVERUL (clientul trimite 0): așa nimeni nu se
//!   poate da drept altcineva;
//! - **secvența** crește cu 1 la fiecare pachet TRIMIS: un gol în secvență
//!   înseamnă pachet pierdut;
//! - **timestamp-ul** (eșantioane la 48 kHz) crește și cât nu trimitem nimic:
//!   un gol doar în timestamp înseamnă pauză în vorbire, nu pierdere.

/// Rata la care lucrează vocea (Opus „fullband").
pub const VOICE_RATE: u32 = 48_000;
/// Un cadru de voce: 20 ms = 960 de eșantioane mono.
pub const VOICE_FRAME: usize = 960;
/// Lungimea antetului.
pub const VOICE_HEADER: usize = 8;
/// Un pachet mai mare decât atât nu e voce la 24–32 kb/s; releul îl aruncă.
pub const VOICE_MAX_PACKET: usize = 512;
/// Numele protocolului în TLS (ALPN).
pub const VOICE_ALPN: &[u8] = b"natrix-voice/1";
/// Numele din certificatul self-signed (verificarea reală e amprenta).
pub const VOICE_SERVER_NAME: &str = "natrix-voice";

/// Un pachet citit din rețea (împrumută payload-ul, fără copiere).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoicePacket<'a> {
    pub speaker: u16,
    pub seq: u16,
    pub timestamp: u32,
    pub payload: &'a [u8],
}

impl<'a> VoicePacket<'a> {
    /// Citește un pachet; `None` dacă e prea scurt, gol sau prea mare.
    pub fn parse(data: &'a [u8]) -> Option<Self> {
        if data.len() <= VOICE_HEADER || data.len() > VOICE_MAX_PACKET {
            return None;
        }
        Some(Self {
            speaker: u16::from_be_bytes([data[0], data[1]]),
            seq: u16::from_be_bytes([data[2], data[3]]),
            timestamp: u32::from_be_bytes([data[4], data[5], data[6], data[7]]),
            payload: &data[VOICE_HEADER..],
        })
    }

    /// Scrie pachetul ca octeți.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(VOICE_HEADER + self.payload.len());
        out.extend_from_slice(&self.speaker.to_be_bytes());
        out.extend_from_slice(&self.seq.to_be_bytes());
        out.extend_from_slice(&self.timestamp.to_be_bytes());
        out.extend_from_slice(self.payload);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pachet_dus_intors() {
        let p = VoicePacket {
            speaker: 7,
            seq: 65_535,
            timestamp: 4_000_000_000,
            payload: &[1, 2, 3],
        };
        let bytes = p.to_bytes();
        assert_eq!(bytes.len(), VOICE_HEADER + 3);
        assert_eq!(VoicePacket::parse(&bytes), Some(p));
    }

    #[test]
    fn pachete_invalide() {
        assert_eq!(VoicePacket::parse(&[]), None);
        assert_eq!(VoicePacket::parse(&[0; VOICE_HEADER]), None, "fără payload");
        assert_eq!(VoicePacket::parse(&[0; VOICE_MAX_PACKET + 1]), None);
    }
}
