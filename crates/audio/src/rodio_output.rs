//! Implementarea reală a ieșirii audio, cu `rodio` (prototip pentru Faza 1–3;
//! în Faza 4 o înlocuim cu un motor propriu symphonia + cpal).

use crate::Output;
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use std::fs::File;
use std::path::Path;
use std::time::Duration;

/// Ieșire pe dispozitivul audio implicit al sistemului.
pub struct RodioOutput {
    // Ordinea câmpurilor contează la `drop`: player-ul se distruge înaintea
    // dispozitivului. Dacă `device` dispare, sunetul se oprește.
    player: Player,
    _device: MixerDeviceSink,
}

impl RodioOutput {
    /// Deschide dispozitivul audio implicit. Trebuie apelat ÎN firul audio.
    pub fn open_default() -> Result<Self, String> {
        let mut device = DeviceSinkBuilder::open_default_sink()
            .map_err(|e| format!("nu pot deschide placa de sunet: {e}"))?;
        // Fără mesajul de log pe care rodio îl scrie la închidere.
        device.log_on_drop(false);
        let player = Player::connect_new(device.mixer());
        Ok(Self {
            player,
            _device: device,
        })
    }
}

impl Output for RodioOutput {
    fn load(&mut self, path: &Path) -> Result<Option<Duration>, String> {
        let file = File::open(path).map_err(|e| format!("nu pot deschide fișierul: {e}"))?;
        // `try_from(File)` setează automat lungimea => seek și durată corecte.
        let decoder =
            rodio::Decoder::try_from(file).map_err(|e| format!("nu pot decoda fișierul: {e}"))?;
        let duration = decoder.total_duration();

        // `clear` scoate piesa veche și pune pauză; `play` repornește.
        self.player.clear();
        self.player.append(decoder);
        self.player.play();
        Ok(duration)
    }

    fn pause(&mut self) {
        self.player.pause();
    }

    fn resume(&mut self) {
        self.player.play();
    }

    fn stop(&mut self) {
        self.player.clear();
    }

    fn seek(&mut self, position: Duration) -> Result<(), String> {
        self.player
            .try_seek(position)
            .map_err(|e| format!("seek eșuat: {e}"))
    }

    fn set_volume(&mut self, volume: f32) {
        self.player.set_volume(volume.clamp(0.0, 1.0));
    }

    fn position(&self) -> Duration {
        self.player.get_pos()
    }

    fn is_finished(&self) -> bool {
        self.player.empty()
    }
}
