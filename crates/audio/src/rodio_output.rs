//! Implementarea reală a ieșirii audio, cu `rodio` (prototip pentru Faza 1–3;
//! în Faza 4 o înlocuim cu un motor propriu symphonia + cpal).

use crate::Output;
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Ieșire pe dispozitivul audio implicit al sistemului.
pub struct RodioOutput {
    // Ordinea câmpurilor contează la `drop`: player-ul se distruge înaintea
    // dispozitivului. Dacă `device` dispare, sunetul se oprește.
    player: Player,
    device: MixerDeviceSink,
    /// Volumul curent; îl reaplicăm pe fiecare `Player` nou.
    volume: f32,
    /// Piesa următoare, deja deschisă și cu decodorul pregătit.
    preloaded: Option<(PathBuf, rodio::Decoder<BufReader<File>>)>,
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
            device,
            volume: 1.0,
            preloaded: None,
        })
    }
}

fn open_decoder(path: &Path) -> Result<rodio::Decoder<BufReader<File>>, String> {
    let file = File::open(path).map_err(|e| format!("nu pot deschide fișierul: {e}"))?;
    // `try_from(File)` setează automat lungimea => seek și durată corecte.
    rodio::Decoder::try_from(file).map_err(|e| format!("nu pot decoda fișierul: {e}"))
}

impl Output for RodioOutput {
    fn preload(&mut self, path: &Path) {
        if self.preloaded.as_ref().is_some_and(|(p, _)| p == path) {
            return;
        }
        // O eroare aici nu contează: `load` o va raporta la momentul potrivit.
        self.preloaded = open_decoder(path).ok().map(|d| (path.to_owned(), d));
    }

    fn load(&mut self, path: &Path, paused: bool) -> Result<Option<Duration>, String> {
        let decoder = match self.preloaded.take() {
            Some((p, d)) if p == path => d,
            _ => open_decoder(path)?,
        };
        let duration = decoder.total_duration();

        // Un `Player` nou pentru fiecare piesă. De ce nu `clear()` + `append()`
        // pe cel vechi? rodio actualizează poziția doar din interiorul sursei
        // care se redă (la 5 ms), așa că imediat după o piesă nouă `get_pos()`
        // ar întoarce încă poziția celei vechi. În plus, `clear()` blochează
        // firul audio până se golește coada. Player-ul vechi se oprește
        // singur când e distrus (drop) la atribuirea de mai jos.
        let player = Player::connect_new(self.device.mixer());
        player.set_volume(self.volume);
        if paused {
            player.pause();
        }
        player.append(decoder);
        self.player = player;
        Ok(duration)
    }

    fn pause(&mut self) {
        self.player.pause();
    }

    fn resume(&mut self) {
        self.player.play();
    }

    fn stop(&mut self) {
        self.player.stop();
    }

    fn seek(&mut self, position: Duration) -> Result<(), String> {
        self.player
            .try_seek(position)
            .map_err(|e| format!("seek eșuat: {e}"))
    }

    fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        self.player.set_volume(self.volume);
    }

    fn position(&self) -> Duration {
        self.player.get_pos()
    }

    fn is_finished(&self) -> bool {
        self.player.empty()
    }
}
