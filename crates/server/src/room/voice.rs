//! Semnalizarea de voce a camerei: cine e în voce, cine vorbește, cine e pe
//! mut. Sunetul nu trece pe aici, ci prin releu (`crate::voice`).

use super::{ConnId, Room};
use natrix_protocol::{ClientMessage, ErrorCode, ServerMessage, VoiceMember};

/// Starea de voce a unui membru.
pub(super) struct InVoice {
    speaker_id: u16,
    muted: bool,
    speaking: bool,
}

impl Room {
    /// Tratează mesajele de voce. Întoarce `false` dacă mesajul nu e de voce.
    pub(super) fn voice_request(
        &mut self,
        device_id: &str,
        conn: ConnId,
        msg: &ClientMessage,
    ) -> bool {
        if !matches!(
            msg,
            ClientMessage::VoiceJoin
                | ClientMessage::VoiceLeave
                | ClientMessage::SpeakingChanged { .. }
                | ClientMessage::MuteChanged { .. }
        ) {
            return false;
        }
        // Doar conexiunea curentă a membrului are cuvânt.
        let Some(i) = self.index_of(device_id).filter(|&i| {
            self.members[i]
                .conn
                .as_ref()
                .is_some_and(|(c, _)| *c == conn)
        }) else {
            return true;
        };
        match msg {
            ClientMessage::VoiceJoin => self.voice_join(i),
            ClientMessage::VoiceLeave => self.voice_leave(i),
            ClientMessage::SpeakingChanged { speaking } => {
                if let Some(v) = &mut self.members[i].voice
                    && v.speaking != *speaking
                {
                    v.speaking = *speaking;
                    let msg = ServerMessage::SpeakingChanged {
                        device_id: device_id.to_string(),
                        speaking: *speaking,
                    };
                    self.broadcast(msg, None);
                }
            }
            ClientMessage::MuteChanged { muted } => {
                if let Some(v) = &mut self.members[i].voice
                    && v.muted != *muted
                {
                    v.muted = *muted;
                    let msg = ServerMessage::MuteChanged {
                        device_id: device_id.to_string(),
                        muted: *muted,
                    };
                    self.broadcast(msg, None);
                }
            }
            _ => {}
        }
        true
    }

    /// Dă un token membrului `i` și anunță camera. Dacă era deja în voce
    /// (reconectare), conexiunea veche e închisă.
    fn voice_join(&mut self, i: usize) {
        let speaker_id = self.next_speaker;
        let Some(relay) = self.registry.voice() else {
            if let Some((_, tx)) = &self.members[i].conn {
                let _ = tx.send(ServerMessage::error(
                    ErrorCode::VoiceUnavailable,
                    "serverul rulează fără voce",
                ));
            }
            return;
        };
        let muted = match &self.members[i].voice {
            Some(old) => {
                relay.revoke(self.db_id, old.speaker_id);
                old.muted
            }
            None => false,
        };
        let msg = ServerMessage::VoiceToken {
            token: relay.grant(self.db_id, speaker_id),
            port: relay.port(),
            fingerprint: relay.fingerprint().to_string(),
            speaker_id,
        };
        self.next_speaker = speaker_id.checked_add(1).unwrap_or(1);
        self.members[i].voice = Some(InVoice {
            speaker_id,
            muted,
            speaking: false,
        });
        if let Some((_, tx)) = &self.members[i].conn {
            let _ = tx.send(msg);
        }
        if let Some(member) = self.voice_member(i) {
            self.broadcast(ServerMessage::VoiceJoined { member }, None);
        }
    }

    /// Scoate membrul `i` din voce (dacă era) și anunță camera.
    pub(super) fn voice_leave(&mut self, i: usize) {
        let Some(v) = self.members[i].voice.take() else {
            return;
        };
        if let Some(relay) = self.registry.voice() {
            relay.revoke(self.db_id, v.speaker_id);
        }
        let device_id = self.members[i].device_id.clone();
        self.broadcast(
            ServerMessage::VoiceLeft {
                device_id,
                speaker_id: v.speaker_id,
            },
            None,
        );
    }

    fn voice_member(&self, i: usize) -> Option<VoiceMember> {
        let m = &self.members[i];
        m.voice.as_ref().map(|v| VoiceMember {
            device_id: m.device_id.clone(),
            speaker_id: v.speaker_id,
            muted: v.muted,
            speaking: v.speaking,
        })
    }

    pub(super) fn voice_members(&self) -> Vec<VoiceMember> {
        (0..self.members.len())
            .filter_map(|i| self.voice_member(i))
            .collect()
    }
}
