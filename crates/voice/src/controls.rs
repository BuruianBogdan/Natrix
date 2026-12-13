//! Comenzile vocii care se schimbă din interfață în timp ce firul de captură
//! lucrează: doar atomice, deci fără lacăte și fără așteptare.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

/// Când se transmite microfonul.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VoiceMode {
    /// Activare vocală: când nivelul trece de prag.
    Vad,
    /// Push-to-talk: cât e ținută tasta.
    Ptt,
}

/// Pragul implicit al activării vocale (dB față de nivelul maxim).
pub const DEFAULT_THRESHOLD_DB: f32 = -45.0;

pub struct VoiceControls {
    ptt_mode: AtomicBool,
    ptt_pressed: AtomicBool,
    muted: AtomicBool,
    threshold_db: AtomicU32,
    level_db: AtomicU32,
    transmitting: AtomicBool,
    noise_suppression: AtomicBool,
    echo_cancellation: AtomicBool,
    agc: AtomicBool,
}

impl Default for VoiceControls {
    fn default() -> Self {
        Self {
            ptt_mode: AtomicBool::new(false),
            ptt_pressed: AtomicBool::new(false),
            muted: AtomicBool::new(false),
            threshold_db: AtomicU32::new(DEFAULT_THRESHOLD_DB.to_bits()),
            level_db: AtomicU32::new(SILENCE_DB.to_bits()),
            transmitting: AtomicBool::new(false),
            noise_suppression: AtomicBool::new(false),
            echo_cancellation: AtomicBool::new(false),
            agc: AtomicBool::new(true),
        }
    }
}

/// Nivelul raportat pentru liniște totală.
pub const SILENCE_DB: f32 = -100.0;

impl VoiceControls {
    pub fn mode(&self) -> VoiceMode {
        if self.ptt_mode.load(Relaxed) {
            VoiceMode::Ptt
        } else {
            VoiceMode::Vad
        }
    }

    pub fn set_mode(&self, mode: VoiceMode) {
        self.ptt_mode.store(mode == VoiceMode::Ptt, Relaxed);
        self.ptt_pressed.store(false, Relaxed);
    }

    pub fn ptt_pressed(&self) -> bool {
        self.ptt_pressed.load(Relaxed)
    }

    pub fn set_ptt_pressed(&self, pressed: bool) {
        self.ptt_pressed.store(pressed, Relaxed);
    }

    pub fn muted(&self) -> bool {
        self.muted.load(Relaxed)
    }

    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Relaxed);
    }

    pub fn threshold_db(&self) -> f32 {
        f32::from_bits(self.threshold_db.load(Relaxed))
    }

    pub fn set_threshold_db(&self, db: f32) {
        self.threshold_db
            .store(db.clamp(-80.0, 0.0).to_bits(), Relaxed);
    }

    /// Nivelul microfonului în ultimele 20 ms (dB), pentru indicatorul din UI.
    pub fn level_db(&self) -> f32 {
        f32::from_bits(self.level_db.load(Relaxed))
    }

    pub(crate) fn set_level_db(&self, db: f32) {
        self.level_db.store(db.to_bits(), Relaxed);
    }

    pub fn noise_suppression(&self) -> bool {
        self.noise_suppression.load(Relaxed)
    }

    pub fn set_noise_suppression(&self, on: bool) {
        self.noise_suppression.store(on, Relaxed);
    }

    pub fn echo_cancellation(&self) -> bool {
        self.echo_cancellation.load(Relaxed)
    }

    pub fn set_echo_cancellation(&self, on: bool) {
        self.echo_cancellation.store(on, Relaxed);
    }

    pub fn agc(&self) -> bool {
        self.agc.load(Relaxed)
    }

    pub fn set_agc(&self, on: bool) {
        self.agc.store(on, Relaxed);
    }

    /// Se transmite chiar acum?
    pub fn transmitting(&self) -> bool {
        self.transmitting.load(Relaxed)
    }

    pub(crate) fn set_transmitting(&self, on: bool) {
        self.transmitting.store(on, Relaxed);
    }

    /// Microfonul s-a oprit.
    pub(crate) fn reset_meter(&self) {
        self.set_level_db(SILENCE_DB);
        self.set_transmitting(false);
    }
}
