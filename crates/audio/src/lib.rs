//! Scheletul motorului audio Canario.
//!
//! Plan (vezi docs/PLAN.md):
//! - Faza 0–3: prototip cu `rodio`.
//! - Faza 4: motor propriu symphonia + cpal, rulat ca ACTOR pe un fir separat;
//!   restul aplicației îi trimite comenzi prin canale, nu îl apelează direct.

use canario_core::TrackId;
use serde::{Deserialize, Serialize};

/// Starea player-ului, așa cum o vede UI-ul.
///
/// `tag = "state"` => în JS primești `{ state: "Playing", track_id, position_ms }`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state")]
pub enum PlayerState {
    /// Nimic încărcat.
    #[default]
    Idle,
    /// Se încarcă / se umple buffer-ul (corespunde stării „Waiting" din SyncPlay).
    Buffering { track_id: TrackId },
    /// Redă piesa, poziția curentă în ms.
    Playing { track_id: TrackId, position_ms: u64 },
    /// Pauză la poziția dată.
    Paused { track_id: TrackId, position_ms: u64 },
}

impl PlayerState {
    /// Piesa curentă, dacă există.
    pub fn track_id(&self) -> Option<&TrackId> {
        match self {
            Self::Idle => None,
            Self::Buffering { track_id }
            | Self::Playing { track_id, .. }
            | Self::Paused { track_id, .. } => Some(track_id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starea_initiala_e_idle() {
        assert_eq!(PlayerState::default(), PlayerState::Idle);
        assert!(PlayerState::default().track_id().is_none());
    }
}
