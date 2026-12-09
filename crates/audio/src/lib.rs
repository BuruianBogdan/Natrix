//! Motorul audio Natrix.
//!
//! # De ce rulează pe un fir separat (modelul „actor")
//!
//! Motorul audio e un **actor**: un fir de execuție care deține singur tot
//! ce ține de sunet (dispozitivul de ieșire, player-ul, coada) și cu care
//! restul aplicației vorbește DOAR prin mesaje:
//!
//! ```text
//!   UI / comenzi Tauri ──Command──►  [ fir audio ]  ──Event──►  UI (Channel)
//! ```
//!
//! Motivele:
//! 1. **Nimeni nu blochează sunetul.** O comandă Tauri lentă, o scanare a
//!    bibliotecii sau un UI ocupat nu pot întârzia firul audio, pentru că nu
//!    împart nimic cu el. Fără mutex-uri partajate = fără blocaje.
//! 2. **Proprietate simplă.** Obiectele rodio/cpal nu pot fi mutate liber
//!    între fire (`!Send` pe unele platforme). Le creăm direct în firul audio
//!    și nu pleacă niciodată de acolo.
//! 3. **Timing precis pentru Faza 3.** Sincronizarea cu prietenii va spune
//!    „pornește piesa X exact la ora de server T". Un fir dedicat, care nu
//!    face altceva, poate executa comanda la momentul potrivit; în Faza 4
//!    același fir va număra cadrele audio scrise pentru precizie sub 50 ms.
//! 4. **Ordine garantată.** Comenzile vin printr-un canal, deci se execută
//!    în ordinea trimiterii (Pause după Play nu poate „sări" înaintea lui).
//!
//! Partea de sunet propriu-zisă e ascunsă în trăsătura [`Output`]. În
//! aplicație folosim [`RodioOutput`]; în teste un `Output` fals, deci testele
//! nu au nevoie de placă de sunet (merg și în CI).

mod actor;
pub mod native;
mod rodio_output;

pub use actor::{AudioEvent, AudioHandle, Command, QueueItem, Scheduled, SyncReport, spawn};
pub use native::{DeviceChoice, NativeOutput, output_devices};
pub use natrix_sync::DriftConfig;
pub use rodio_output::RodioOutput;

use natrix_core::TrackId;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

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

/// Ieșirea audio, văzută de actor. O implementare redă o singură piesă la
/// un moment dat; coada și logica „piesa următoare" sunt în actor.
pub trait Output {
    /// Încarcă fișierul (înlocuiește ce era înainte) și îl pornește, sau îl
    /// lasă în pauză la început dacă `paused`. Întoarce durata, dacă o știe.
    fn load(&mut self, path: &Path, paused: bool) -> Result<Option<Duration>, String>;
    /// Deschide dinainte fișierul care urmează, ca `load` să fie instant.
    /// Implicit nu face nimic.
    fn preload(&mut self, _path: &Path) {}
    fn pause(&mut self);
    fn resume(&mut self);
    /// Oprește și golește.
    fn stop(&mut self);
    fn seek(&mut self, position: Duration) -> Result<(), String>;
    /// Volum liniar, 0.0 = mut, 1.0 = original.
    fn set_volume(&mut self, volume: f32);
    /// Poziția curentă ÎN FIȘIER (nu timpul scurs), măsurată pe cât a
    /// consumat efectiv placa de sunet.
    fn position(&self) -> Duration;
    /// Viteza de redare (1.0 = normal). Folosită de corecția de drift.
    /// Implicit nu face nimic (ieșirile care n-o suportă ignoră corecția fină).
    fn set_speed(&mut self, _rate: f64) {}
    /// Un „clic" scurt de metronom, AUZIT peste `delay` (asistentul de calibrare).
    fn play_click(&mut self, _delay: Duration) {}
    /// În coada locală piesele se pot lega fără pauză (gapless); în cameră
    /// nu, pentru că următoarea piesă o pornește serverul.
    fn set_gapless(&mut self, _gapless: bool) {}
    /// Latența ieșirii raportată de sistem (deja scăzută din `position()`).
    fn output_latency(&self) -> Duration {
        Duration::ZERO
    }
    /// Schimbă placa de sunet (`None` = cea implicită).
    fn set_device(&mut self, _name: Option<String>) -> Result<(), String> {
        Err("ieșirea curentă nu permite alegerea dispozitivului".into())
    }
    /// Apelat periodic de actor (~la 10 ms), pentru treburi de întreținere.
    fn tick(&mut self) {}
    /// `true` când piesa încărcată s-a terminat.
    fn is_finished(&self) -> bool;
}

/// Un `Output` ales la rulare (ex. după o setare) se folosește la fel ca unul concret.
impl Output for Box<dyn Output> {
    fn load(&mut self, path: &Path, paused: bool) -> Result<Option<Duration>, String> {
        (**self).load(path, paused)
    }
    fn preload(&mut self, path: &Path) {
        (**self).preload(path)
    }
    fn pause(&mut self) {
        (**self).pause()
    }
    fn resume(&mut self) {
        (**self).resume()
    }
    fn stop(&mut self) {
        (**self).stop()
    }
    fn seek(&mut self, position: Duration) -> Result<(), String> {
        (**self).seek(position)
    }
    fn set_volume(&mut self, volume: f32) {
        (**self).set_volume(volume)
    }
    fn position(&self) -> Duration {
        (**self).position()
    }
    fn is_finished(&self) -> bool {
        (**self).is_finished()
    }
    fn set_speed(&mut self, rate: f64) {
        (**self).set_speed(rate)
    }
    fn play_click(&mut self, delay: Duration) {
        (**self).play_click(delay)
    }
    fn set_gapless(&mut self, gapless: bool) {
        (**self).set_gapless(gapless)
    }
    fn output_latency(&self) -> Duration {
        (**self).output_latency()
    }
    fn set_device(&mut self, name: Option<String>) -> Result<(), String> {
        (**self).set_device(name)
    }
    fn tick(&mut self) {
        (**self).tick()
    }
}

/// Deschide motorul audio ales: `"native"` (motorul propriu, implicit) sau
/// `"rodio"` (cel vechi, păstrat temporar pentru comparație).
pub fn open_engine(engine: &str, device: Option<String>) -> Result<Box<dyn Output>, String> {
    match engine {
        "rodio" => Ok(Box::new(RodioOutput::open_default()?)),
        _ => Ok(Box::new(NativeOutput::open(DeviceChoice::System(device))?)),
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
