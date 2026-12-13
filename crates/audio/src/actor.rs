//! Actorul audio: firul care primește comenzi și trimite evenimente.

use crate::{Output, PlayerState};
use natrix_core::TrackId;
use natrix_sync::{Correction, DriftConfig, DriftController};
use serde::Serialize;

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Cât de des trimitem poziția către UI (4 Hz).
const POSITION_INTERVAL: Duration = Duration::from_millis(250);

/// Sub această diferență nu facem seek la o comandă programată.
const SEEK_TOLERANCE: Duration = Duration::from_millis(40);

/// Cât de des verificăm drift-ul în redarea sincronizată.
const DRIFT_INTERVAL: Duration = Duration::from_millis(500);

/// În modul economic (fereastra ascunsă, de obicei în timpul unui joc):
/// verificări mai rare. O corecție începută continuă însă la ritmul normal,
/// ca viteza să nu rămână schimbată prea mult.
const LOW_POWER_DRIFT_INTERVAL: Duration = Duration::from_secs(2);

/// Cât de des se trezește actorul fără comenzi. Comenzile programate și cele
/// din canal îl trezesc oricum exact la timp, în ambele moduri.
const TICK: Duration = Duration::from_millis(50);
const LOW_POWER_TICK: Duration = Duration::from_millis(200);

/// Linia de timp a redării sincronizate: „la momentul `at` eram la
/// `position_ms`" (+ cât a trecut de atunci, dacă nu e pauză).
#[derive(Debug, Clone, Copy)]
struct Timeline {
    position_ms: u64,
    at: Instant,
    paused: bool,
}

/// „Înapoi" după mai mult de atâtea secunde repornește piesa curentă
/// (ca în majoritatea playerelor), altfel sare la piesa anterioară.
const RESTART_THRESHOLD: Duration = Duration::from_secs(3);

/// O piesă din coadă: ID-ul ei + unde e fișierul pe acest calculator.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueItem {
    pub id: TrackId,
    pub path: PathBuf,
}

/// Comenzile pe care le acceptă actorul.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Redă o singură piesă (coada devine doar piesa asta).
    Play(QueueItem),
    /// Înlocuiește coada și pornește de la poziția `start` din ea.
    PlayQueue {
        items: Vec<QueueItem>,
        start: usize,
    },
    Pause,
    Resume,
    Stop,
    /// Sari la poziția dată, în milisecunde.
    Seek(u64),
    /// Volum 0.0–1.0.
    SetVolume(f32),
    Next,
    Previous,
    /// Redare sincronizată (cameră): „la momentul local `at`, fii la
    /// poziția `position_ms` a piesei `item`, în redare sau în pauză".
    /// Dacă `at` a trecut deja (mesaj întârziat, intrare târzie), pornim
    /// imediat, cu poziția mutată înainte cât a întârziat.
    Schedule(Scheduled),
    /// Încarcă piesa în pauză, la început (starea Waiting a camerei).
    /// Răspunde cu `Prepared` sau `Error`.
    Prepare(QueueItem),
    /// Deschide dinainte fișierul următor, ca trecerea să fie rapidă.
    Preload(PathBuf),
    /// Întârzierea ieșirii audio a acestui dispozitiv (ms), ex. 180 pentru
    /// căști Bluetooth. Redarea sincronizată pornește cu atât mai devreme,
    /// ca sunetul să AJUNGĂ la urechi în același moment ca la ceilalți.
    SetLatency(i64),
    /// Alege placa de sunet după nume (`None` = cea implicită a sistemului).
    SetOutputDevice(Option<String>),
    /// Modul economic: nimeni nu se uită la fereastră, deci nu mai trimitem
    /// poziția și verificăm drift-ul mai rar. Sunetul nu se schimbă.
    SetLowPower(bool),
    /// Pragurile corecției de drift.
    SetDriftConfig(DriftConfig),
    /// Metronom pentru calibrare: `count` clicuri la `interval`, începând la `start`.
    Clicks {
        start: Instant,
        interval: Duration,
        count: u32,
    },
    /// Oprește firul audio.
    Shutdown,
}

/// O comandă de redare programată la un moment exact.
#[derive(Debug, Clone, PartialEq)]
pub struct Scheduled {
    pub item: QueueItem,
    pub position_ms: u64,
    /// Momentul local (ceas monoton) la care se aplică.
    pub at: Instant,
    pub paused: bool,
}

/// Evenimentele trimise de actor.
///
/// `tag = "type"` => în JS: `{ type: "Position", position_ms, duration_ms }`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type")]
pub enum AudioEvent {
    /// Starea s-a schimbat (play/pauză/piesă nouă/oprit).
    StateChanged { state: PlayerState },
    /// Poziția curentă, de ~4 ori pe secundă cât timp se redă.
    Position { position_ms: u64, duration_ms: u64 },
    /// O piesă s-a terminat natural (nu prin skip).
    TrackEnded { track_id: TrackId },
    /// Ceva n-a mers (fișier lipsă, decodare eșuată...). Actorul continuă.
    Error { message: String },
    /// Piesa cerută cu `Prepare` e încărcată și gata de pornire.
    Prepared { track_id: TrackId },
    /// Raportul corecției de drift (la ~500 ms, doar în redarea sincronizată).
    Sync(SyncReport),
}

/// Ce a văzut și ce a făcut corecția de drift (pentru ecranul de Debug).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SyncReport {
    /// Unde ar trebui să fie playerul (ms în piesă, cu offset-ul de latență).
    pub expected_ms: f64,
    /// Unde e de fapt.
    pub actual_ms: f64,
    /// `expected − actual`: pozitiv = în urmă.
    pub drift_ms: f64,
    /// Viteza aplicată acum (1.0 = normal).
    pub rate: f64,
    /// `true` dacă tocmai s-a făcut seek pentru corecție.
    pub seeked: bool,
    /// Offset-ul manual din setări (ex. căști Bluetooth care nu-și raportează latența).
    pub latency_ms: i64,
    /// Latența ieșirii raportată de sistem, compensată automat (ms).
    pub output_latency_ms: f64,
}

/// „Telecomanda" actorului. Se poate clona și trimite oriunde: e doar
/// capătul de trimitere al unui canal.
#[derive(Debug, Clone)]
pub struct AudioHandle {
    tx: Sender<Command>,
}

impl AudioHandle {
    /// Trimite o comandă. Întoarce `false` dacă firul audio s-a oprit.
    pub fn send(&self, cmd: Command) -> bool {
        self.tx.send(cmd).is_ok()
    }
}

/// Pornește actorul pe un fir nou.
///
/// `make_output` e apelat ÎN firul audio (vezi motivul 2 din `lib.rs`).
/// Întoarce telecomanda, receptorul de evenimente și handle-ul firului.
pub fn spawn<O, F>(make_output: F) -> (AudioHandle, Receiver<AudioEvent>, JoinHandle<()>)
where
    O: Output,
    F: FnOnce() -> Result<O, String> + Send + 'static,
{
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (evt_tx, evt_rx) = mpsc::channel();

    let thread = thread::Builder::new()
        .name("natrix-audio".into())
        .spawn(move || match make_output() {
            Ok(output) => Actor::new(output, evt_tx).run(cmd_rx),
            Err(message) => {
                tracing::error!("{message}");
                let _ = evt_tx.send(AudioEvent::Error { message });
            }
        })
        .expect("nu pot porni firul audio");

    (AudioHandle { tx: cmd_tx }, evt_rx, thread)
}

/// Starea internă a actorului. Trăiește doar în firul audio.
struct Actor<O: Output> {
    output: O,
    events: Sender<AudioEvent>,
    queue: Vec<QueueItem>,
    /// Indexul piesei curente în coadă; `None` = nimic încărcat.
    current: Option<usize>,
    paused: bool,
    duration: Duration,
    last_position_sent: Instant,
    /// Comanda programată care așteaptă momentul ei.
    pending: Option<Scheduled>,
    /// Redarea sincronizată activă (cameră); `None` = redare locală obișnuită.
    timeline: Option<Timeline>,
    drift: DriftController,
    rate: f64,
    latency_ms: i64,
    last_drift_check: Instant,
    low_power: bool,
}

impl<O: Output> Actor<O> {
    fn new(output: O, events: Sender<AudioEvent>) -> Self {
        Self {
            output,
            events,
            queue: Vec::new(),
            current: None,
            paused: false,
            duration: Duration::ZERO,
            last_position_sent: Instant::now(),
            pending: None,
            timeline: None,
            drift: DriftController::default(),
            rate: 1.0,
            latency_ms: 0,
            last_drift_check: Instant::now(),
            low_power: false,
        }
    }

    /// Bucla principală. `recv_timeout` ne trezește și când nu vin comenzi,
    /// ca să trimitem poziția și să observăm sfârșitul piesei.
    fn run(mut self, commands: Receiver<Command>) {
        loop {
            // Ne trezim fie la tick-ul obișnuit, fie exact la momentul unei
            // comenzi programate, dacă vine mai devreme.
            let mut timeout = if self.low_power { LOW_POWER_TICK } else { TICK };
            if let Some(p) = &self.pending {
                timeout = timeout.min(self.trigger(p).saturating_duration_since(Instant::now()));
            }
            match commands.recv_timeout(timeout) {
                Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(cmd) => self.handle(cmd),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.tick();
        }
        self.output.stop();
    }

    fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::Play(item) => {
                self.leave_sync();
                self.output.set_gapless(true);
                self.play_queue(vec![item], 0)
            }
            Command::PlayQueue { items, start } => {
                self.leave_sync();
                // Coada locală: piesele se leagă fără pauză.
                self.output.set_gapless(true);
                self.play_queue(items, start)
            }
            Command::Pause => {
                if self.current.is_some() && !self.paused {
                    self.output.pause();
                    self.paused = true;
                    self.emit_state();
                }
            }
            Command::Resume => {
                if self.current.is_some() && self.paused {
                    self.output.resume();
                    self.paused = false;
                    self.emit_state();
                }
            }
            Command::Stop => {
                self.pending = None;
                self.leave_sync();
                self.stop();
            }
            Command::Seek(ms) => {
                if self.current.is_some() {
                    match self.output.seek(Duration::from_millis(ms)) {
                        Ok(()) => {
                            self.emit_state();
                            self.emit_position();
                        }
                        Err(message) => self.emit(AudioEvent::Error { message }),
                    }
                }
            }
            Command::SetVolume(v) => self.output.set_volume(v),
            Command::Next => {
                if let Some(i) = self.current {
                    self.advance_from(i + 1);
                }
            }
            Command::Previous => {
                if let Some(i) = self.current {
                    if self.output.position() > RESTART_THRESHOLD || i == 0 {
                        // Repornim piesa curentă.
                        self.load_index(i);
                    } else {
                        self.load_index(i - 1);
                    }
                }
            }
            Command::Schedule(s) => {
                // În cameră, piesa următoare o pornește serverul, nu noi.
                self.output.set_gapless(false);
                self.schedule(s)
            }
            Command::Prepare(item) => {
                self.output.set_gapless(false);
                self.pending = None;
                if self.load_item(item.clone(), true) {
                    self.emit(AudioEvent::Prepared { track_id: item.id });
                }
            }
            Command::Preload(path) => self.output.preload(&path),
            Command::SetOutputDevice(name) => {
                if let Err(message) = self.output.set_device(name) {
                    self.emit(AudioEvent::Error { message });
                }
            }
            Command::SetLatency(ms) => {
                self.latency_ms = ms;
                // Reaplicăm linia de timp, ca diferența să se vadă imediat.
                self.last_drift_check = Instant::now() - LOW_POWER_DRIFT_INTERVAL;
            }
            Command::SetLowPower(on) => {
                self.low_power = on;
                if !on {
                    // Fereastra a revenit: îi spunem imediat unde suntem.
                    self.emit_state();
                    self.emit_position();
                }
            }
            Command::SetDriftConfig(c) => self.drift.set_config(c),
            Command::Clicks {
                start,
                interval,
                count,
            } => {
                let now = Instant::now();
                for i in 0..count {
                    let at = start + interval * i;
                    self.output.play_click(at.saturating_duration_since(now));
                }
            }
            Command::Shutdown => {} // tratat în `run`
        }
    }

    /// Momentul local la care trebuie EXECUTATĂ o comandă ca să se AUDĂ la
    /// `s.at`: mai devreme cu latența ieșirii raportată de sistem (buffer +
    /// placă) plus offset-ul manual din setări (ce nu raportează sistemul,
    /// ex. unele căști Bluetooth). Fără seek: pur și simplu pornim mai devreme.
    /// Pauza se execută la momentul ei exact (oprirea sunetului se aude
    /// oricum cu latența, la fel la toți).
    fn trigger(&self, s: &Scheduled) -> Instant {
        if s.paused {
            return s.at;
        }
        let lead_ms = self.output.output_latency().as_millis() as i64 + self.latency_ms;
        if lead_ms >= 0 {
            s.at.checked_sub(Duration::from_millis(lead_ms as u64))
                .unwrap_or(s.at)
        } else {
            s.at + Duration::from_millis(lead_ms.unsigned_abs())
        }
    }

    /// Primește o comandă programată: încarcă piesa dacă e alta, apoi o
    /// aplică acum (dacă momentul a trecut) sau o ține până atunci.
    fn schedule(&mut self, s: Scheduled) {
        let same_item = self.current.is_some_and(|i| self.queue[i] == s.item);
        if !same_item && !self.load_item(s.item.clone(), true) {
            self.pending = None;
            return;
        }
        if self.trigger(&s) <= Instant::now() {
            if same_item && self.retime(&s) {
                return;
            }
            self.apply(s);
        } else {
            // Până la momentul programat, piesa stă (în pauză dacă abia s-a încărcat).
            self.pending = Some(s);
        }
    }

    /// O nouă linie de timp pentru piesa care se redă deja (ex. estimarea
    /// ceasului s-a rafinat cu câteva ms). Dacă playerul e deja aproape de
    /// noua țintă, doar mutăm linia de timp: fără seek, fără să oprim o
    /// corecție de viteză în curs. Întoarce `true` dacă a fost suficient.
    fn retime(&mut self, s: &Scheduled) -> bool {
        let Some(t) = self.timeline else { return false };
        if s.paused || t.paused || self.paused {
            return false;
        }
        let new = Timeline {
            position_ms: s.position_ms,
            at: s.at,
            paused: false,
        };
        let expected = self.expected_ms(&new, Instant::now());
        let actual = self.output.position().as_secs_f64() * 1000.0;
        if (expected - actual).abs() > SEEK_TOLERANCE.as_secs_f64() * 1000.0 {
            return false;
        }
        self.pending = None;
        self.timeline = Some(new);
        true
    }

    /// Execută comanda programată: poziționează piesa și pornește / oprește.
    fn apply(&mut self, s: Scheduled) {
        self.pending = None;
        // Dacă am întârziat (sau am intrat târziu), piesa ar trebui să fie
        // deja mai departe cu atât.
        // Comanda se execută cu latența ieșirii MAI DEVREME (vezi `trigger`),
        // deci la momentul declanșării suntem fix la `position_ms`. Dacă am
        // întârziat (sau am intrat târziu), sărim înainte cât am întârziat.
        let late = Instant::now().saturating_duration_since(self.trigger(&s));
        let target = if s.paused {
            Duration::from_millis(s.position_ms)
        } else {
            Duration::from_millis(s.position_ms) + late
        };
        // Linie de timp nouă: viteza revine la normal, corecția o ia de la capăt.
        // (Așa nu „moștenim" o corecție veche după pauză/reluare, cum se
        // întâmplă în alte playere.)
        self.timeline = Some(Timeline {
            position_ms: s.position_ms,
            at: s.at,
            paused: s.paused,
        });
        self.drift.reset();
        self.set_rate(1.0);
        self.last_drift_check = Instant::now();
        // Seek doar dacă diferența se aude (un seek inutil poate da un mic „clic").
        let current = self.output.position();
        let diff = current.abs_diff(target);
        if diff > SEEK_TOLERANCE
            && let Err(message) = self.output.seek(target)
        {
            self.emit(AudioEvent::Error { message });
        }
        if s.paused {
            self.output.pause();
        } else {
            self.output.resume();
        }
        self.paused = s.paused;
        self.emit_state();
        self.emit_position();
    }

    /// Apelat periodic: sfârșit de piesă + trimiterea poziției.
    fn set_rate(&mut self, rate: f64) {
        if (rate - self.rate).abs() > 1e-9 {
            self.rate = rate;
            self.output.set_speed(rate);
        }
    }

    /// Ieșim din redarea sincronizată (comenzi locale, stop).
    fn leave_sync(&mut self) {
        self.timeline = None;
        self.drift.reset();
        self.set_rate(1.0);
    }

    /// Unde ar trebui să fie playerul acum, după linia de timp (ms).
    fn expected_ms(&self, t: &Timeline, now: Instant) -> f64 {
        if t.paused {
            return t.position_ms as f64;
        }
        let elapsed = now.saturating_duration_since(t.at).as_secs_f64() * 1000.0;
        t.position_ms as f64 + elapsed + self.latency_ms as f64
    }

    /// Corecția de drift (la `DRIFT_INTERVAL`, doar cât se redă sincronizat).
    fn check_drift(&mut self) {
        let Some(t) = self.timeline else { return };
        if t.paused || self.paused || self.current.is_none() || self.pending.is_some() {
            return;
        }
        let now = Instant::now();
        let interval = if self.low_power && self.rate == 1.0 {
            LOW_POWER_DRIFT_INTERVAL
        } else {
            DRIFT_INTERVAL
        };
        if now.duration_since(self.last_drift_check) < interval {
            return;
        }
        self.last_drift_check = now;
        let expected = self.expected_ms(&t, now);
        let actual = self.output.position().as_secs_f64() * 1000.0;
        let mut seeked = false;
        match self.drift.update(expected, actual) {
            Correction::None => self.set_rate(1.0),
            Correction::Rate(r) => self.set_rate(r),
            Correction::Seek(ms) => {
                self.set_rate(1.0);
                match self.output.seek(Duration::from_millis(ms)) {
                    Ok(()) => seeked = true,
                    Err(message) => self.emit(AudioEvent::Error { message }),
                }
            }
        }
        self.emit(AudioEvent::Sync(SyncReport {
            expected_ms: expected,
            actual_ms: actual,
            drift_ms: expected - actual,
            rate: self.rate,
            seeked,
            latency_ms: self.latency_ms,
            output_latency_ms: self.output.output_latency().as_secs_f64() * 1000.0,
        }));
    }

    fn tick(&mut self) {
        self.output.tick();
        if self
            .pending
            .as_ref()
            .is_some_and(|p| self.trigger(p) <= Instant::now())
        {
            let s = self.pending.take().unwrap();
            self.apply(s);
        }
        self.check_drift();
        let Some(i) = self.current else { return };
        if self.paused {
            return;
        }
        if self.output.is_finished() {
            let id = self.queue[i].id;
            self.emit(AudioEvent::TrackEnded { track_id: id });
            self.advance_from(i + 1);
        } else if !self.low_power && self.last_position_sent.elapsed() >= POSITION_INTERVAL {
            self.emit_position();
        }
    }

    /// Încarcă o singură piesă (modul cameră: coada o ține serverul).
    fn load_item(&mut self, item: QueueItem, paused: bool) -> bool {
        self.queue = vec![item];
        self.load_index_with(0, paused)
    }

    fn play_queue(&mut self, items: Vec<QueueItem>, start: usize) {
        self.pending = None;
        self.queue = items;
        if start < self.queue.len() {
            self.advance_from(start);
        } else {
            self.stop();
        }
    }

    /// Încarcă prima piesă redabilă începând cu `index`; fișierele care dau
    /// eroare sunt sărite. La capătul cozii ne oprim.
    fn advance_from(&mut self, mut index: usize) {
        while index < self.queue.len() {
            if self.load_index(index) {
                return;
            }
            index += 1;
        }
        self.stop();
    }

    /// Încarcă piesa `index` din coadă. Întoarce `true` dacă a mers.
    fn load_index(&mut self, index: usize) -> bool {
        self.load_index_with(index, false)
    }

    fn load_index_with(&mut self, index: usize, paused: bool) -> bool {
        let item = self.queue[index].clone();
        match self.output.load(&item.path, paused) {
            Ok(duration) => {
                self.current = Some(index);
                self.paused = paused;
                // Deschidem dinainte piesa următoare din coadă.
                if let Some(next) = self.queue.get(index + 1) {
                    self.output.preload(&next.path.clone());
                }
                self.duration = duration.unwrap_or_default();
                self.emit_state();
                self.emit_position();
                true
            }
            Err(message) => {
                self.emit(AudioEvent::Error {
                    message: format!("{}: {message}", item.path.display()),
                });
                false
            }
        }
    }

    fn stop(&mut self) {
        self.output.stop();
        let was_active = self.current.is_some();
        self.current = None;
        self.paused = false;
        self.duration = Duration::ZERO;
        if was_active {
            self.emit_state();
        }
    }

    fn state(&self) -> PlayerState {
        match self.current {
            None => PlayerState::Idle,
            Some(i) => {
                let track_id = self.queue[i].id;
                let position_ms = self.output.position().as_millis() as u64;
                if self.paused {
                    PlayerState::Paused {
                        track_id,
                        position_ms,
                    }
                } else {
                    PlayerState::Playing {
                        track_id,
                        position_ms,
                    }
                }
            }
        }
    }

    fn emit_state(&mut self) {
        let state = self.state();
        self.emit(AudioEvent::StateChanged { state });
    }

    fn emit_position(&mut self) {
        self.last_position_sent = Instant::now();
        self.emit(AudioEvent::Position {
            position_ms: self.output.position().as_millis() as u64,
            duration_ms: self.duration.as_millis() as u64,
        });
    }

    fn emit(&self, event: AudioEvent) {
        // Dacă nimeni nu mai ascultă, nu e o eroare: ignorăm.
        let _ = self.events.send(event);
    }
}

#[cfg(test)]
mod tests {
    //! Testele folosesc un `Output` fals: fără placă de sunet, merg și în CI.

    use super::*;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    /// Ce „face" ieșirea falsă; testul o poate inspecta și modifica.
    #[derive(Default)]
    struct FakeState {
        loaded: Option<PathBuf>,
        paused: bool,
        finished: bool,
        position: Duration,
        volume: f32,
        preloaded: Option<PathBuf>,
    }

    #[derive(Clone, Default)]
    struct FakeOutput(Arc<Mutex<FakeState>>);

    impl Output for FakeOutput {
        fn load(&mut self, path: &Path, paused: bool) -> Result<Option<Duration>, String> {
            if path.to_string_lossy().contains("stricat") {
                return Err("fișier corupt".into());
            }
            let mut s = self.0.lock().unwrap();
            s.loaded = Some(path.to_owned());
            s.paused = paused;
            s.finished = false;
            s.position = Duration::ZERO;
            Ok(Some(Duration::from_secs(180)))
        }
        fn pause(&mut self) {
            self.0.lock().unwrap().paused = true;
        }
        fn resume(&mut self) {
            self.0.lock().unwrap().paused = false;
        }
        fn stop(&mut self) {
            self.0.lock().unwrap().loaded = None;
        }
        fn seek(&mut self, position: Duration) -> Result<(), String> {
            self.0.lock().unwrap().position = position;
            Ok(())
        }
        fn set_volume(&mut self, volume: f32) {
            self.0.lock().unwrap().volume = volume;
        }
        fn preload(&mut self, path: &Path) {
            self.0.lock().unwrap().preloaded = Some(path.to_owned());
        }
        fn position(&self) -> Duration {
            self.0.lock().unwrap().position
        }
        fn is_finished(&self) -> bool {
            self.0.lock().unwrap().finished
        }
    }

    fn item(name: &str) -> QueueItem {
        QueueItem {
            id: TrackId::from_content(name.as_bytes()),
            path: PathBuf::from(format!("/muzica/{name}.mp3")),
        }
    }

    /// Așteaptă următorul eveniment de stare (ignorând Position).
    fn next_state(rx: &Receiver<AudioEvent>) -> PlayerState {
        loop {
            match rx
                .recv_timeout(Duration::from_secs(2))
                .expect("niciun eveniment")
            {
                AudioEvent::StateChanged { state } => return state,
                AudioEvent::Position { .. } => continue,
                other => panic!("eveniment neașteptat: {other:?}"),
            }
        }
    }

    fn start() -> (AudioHandle, Receiver<AudioEvent>, FakeOutput) {
        let fake = FakeOutput::default();
        let f = fake.clone();
        let (handle, rx, _thread) = spawn(move || Ok(f));
        (handle, rx, fake)
    }

    fn playing(it: &QueueItem) -> PlayerState {
        PlayerState::Playing {
            track_id: it.id,
            position_ms: 0,
        }
    }

    #[test]
    fn play_pauza_resume_stop() {
        let (h, rx, fake) = start();
        let a = item("a");

        h.send(Command::Play(a.clone()));
        assert_eq!(next_state(&rx), playing(&a));

        h.send(Command::Pause);
        assert!(matches!(next_state(&rx), PlayerState::Paused { .. }));
        assert!(fake.0.lock().unwrap().paused);

        h.send(Command::Resume);
        assert!(matches!(next_state(&rx), PlayerState::Playing { .. }));

        h.send(Command::Stop);
        assert_eq!(next_state(&rx), PlayerState::Idle);
        assert!(fake.0.lock().unwrap().loaded.is_none());
    }

    #[test]
    fn modul_economic_tace_dar_schimba_piesa() {
        let (h, rx, fake) = start();
        let (a, b) = (item("a"), item("b"));
        h.send(Command::PlayQueue {
            items: vec![a.clone(), b.clone()],
            start: 0,
        });
        assert_eq!(next_state(&rx), playing(&a));
        h.send(Command::SetLowPower(true));
        // Golim ce era deja pe drum, apoi nu mai are voie să vină nimic.
        while rx.recv_timeout(Duration::from_millis(100)).is_ok() {}
        assert!(
            rx.recv_timeout(Duration::from_millis(700)).is_err(),
            "fără poziție cât e ascuns"
        );

        fake.0.lock().unwrap().finished = true;
        let event = rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(event, AudioEvent::TrackEnded { track_id: a.id });
        assert_eq!(next_state(&rx), playing(&b));

        // La revenire primim imediat starea și poziția.
        while rx.recv_timeout(Duration::from_millis(100)).is_ok() {}
        h.send(Command::SetLowPower(false));
        assert_eq!(next_state(&rx), playing(&b));
        assert!(matches!(
            rx.recv_timeout(Duration::from_millis(100)),
            Ok(AudioEvent::Position { .. })
        ));
    }

    #[test]
    fn trece_automat_la_piesa_urmatoare_si_se_opreste_la_final() {
        let (h, rx, fake) = start();
        let (a, b) = (item("a"), item("b"));

        h.send(Command::PlayQueue {
            items: vec![a.clone(), b.clone()],
            start: 0,
        });
        assert_eq!(next_state(&rx), playing(&a));

        // Simulăm sfârșitul piesei `a`.
        fake.0.lock().unwrap().finished = true;
        loop {
            match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
                AudioEvent::TrackEnded { track_id } => {
                    assert_eq!(track_id, a.id);
                    break;
                }
                AudioEvent::Position { .. } => {}
                other => panic!("neașteptat: {other:?}"),
            }
        }
        assert_eq!(next_state(&rx), playing(&b));

        // Și `b` se termină => coada s-a epuizat => Idle.
        fake.0.lock().unwrap().finished = true;
        loop {
            if let AudioEvent::StateChanged { state } =
                rx.recv_timeout(Duration::from_secs(2)).unwrap()
            {
                assert_eq!(state, PlayerState::Idle);
                break;
            }
        }
    }

    #[test]
    fn next_previous_si_repornire() {
        let (h, rx, fake) = start();
        let (a, b, c) = (item("a"), item("b"), item("c"));
        h.send(Command::PlayQueue {
            items: vec![a.clone(), b.clone(), c.clone()],
            start: 1,
        });
        assert_eq!(next_state(&rx), playing(&b));

        h.send(Command::Next);
        assert_eq!(next_state(&rx), playing(&c));

        h.send(Command::Previous);
        assert_eq!(next_state(&rx), playing(&b));

        // După 3 s, „înapoi" repornește piesa curentă.
        fake.0.lock().unwrap().position = Duration::from_secs(10);
        h.send(Command::Previous);
        assert_eq!(next_state(&rx), playing(&b));
    }

    #[test]
    fn seek_si_volum() {
        let (h, rx, fake) = start();
        let a = item("a");
        h.send(Command::Play(a.clone()));
        next_state(&rx);

        h.send(Command::Seek(42_000));
        assert_eq!(
            next_state(&rx),
            PlayerState::Playing {
                track_id: a.id,
                position_ms: 42_000
            }
        );

        h.send(Command::SetVolume(0.3));
        h.send(Command::Pause); // ne asigurăm că SetVolume a fost procesat
        next_state(&rx);
        assert_eq!(fake.0.lock().unwrap().volume, 0.3);
    }

    #[test]
    fn fisierul_stricat_e_sarit() {
        let (h, rx, _fake) = start();
        let (rau, bun) = (item("stricat"), item("bun"));
        h.send(Command::PlayQueue {
            items: vec![rau, bun.clone()],
            start: 0,
        });
        let first = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(first, AudioEvent::Error { .. }));
        assert_eq!(next_state(&rx), playing(&bun));
    }

    #[test]
    fn comenzile_fara_piesa_nu_schimba_starea() {
        let (h, rx, _fake) = start();
        h.send(Command::Pause);
        h.send(Command::Next);
        h.send(Command::Seek(1000));
        h.send(Command::Play(item("a")));
        // Primul eveniment e direct Playing, nu Paused/Idle.
        assert!(matches!(next_state(&rx), PlayerState::Playing { .. }));
    }

    #[test]
    fn trimite_pozitia_periodic() {
        let (h, rx, _fake) = start();
        h.send(Command::Play(item("a")));
        let mut positions = 0;
        let deadline = Instant::now() + Duration::from_millis(800);
        while Instant::now() < deadline {
            if let Ok(AudioEvent::Position { duration_ms, .. }) =
                rx.recv_timeout(Duration::from_millis(100))
            {
                assert_eq!(duration_ms, 180_000);
                positions += 1;
            }
        }
        // 1 imediat la load + ~3 în 800 ms.
        assert!(positions >= 3, "doar {positions} poziții");
    }

    /// Așteaptă primul eveniment de stare care se potrivește.
    fn wait_state(
        rx: &Receiver<AudioEvent>,
        f: impl Fn(&PlayerState) -> bool,
    ) -> (PlayerState, Instant) {
        loop {
            if let AudioEvent::StateChanged { state } = rx
                .recv_timeout(Duration::from_secs(2))
                .expect("niciun eveniment")
                && f(&state)
            {
                return (state, Instant::now());
            }
        }
    }

    #[test]
    fn porneste_exact_la_momentul_programat() {
        let (h, rx, fake) = start();
        let a = item("a");
        let at = Instant::now() + Duration::from_millis(150);
        h.send(Command::Schedule(Scheduled {
            item: a.clone(),
            position_ms: 5_000,
            at,
            paused: false,
        }));
        // Întâi piesa e încărcată în pauză...
        let (first, _) = wait_state(&rx, |_| true);
        assert!(matches!(first, PlayerState::Paused { .. }));
        // ...și pornește abia la momentul programat, de la poziția cerută.
        let (playing, when) = wait_state(&rx, |s| matches!(s, PlayerState::Playing { .. }));
        assert!(when >= at, "a pornit cu {:?} prea devreme", at - when);
        assert!(
            when - at < Duration::from_millis(30),
            "întârziere {:?}",
            when - at
        );
        match playing {
            PlayerState::Playing { position_ms, .. } => {
                assert!((5_000..5_030).contains(&position_ms))
            }
            _ => unreachable!(),
        }
        assert!(!fake.0.lock().unwrap().paused);
    }

    #[test]
    fn comanda_intarziata_porneste_mai_departe() {
        let (h, rx, fake) = start();
        // Momentul a trecut acum 1 s (ex. intrare târzie): piesa trebuie să
        // fie deja la 5 s + 1 s.
        h.send(Command::Schedule(Scheduled {
            item: item("a"),
            position_ms: 5_000,
            at: Instant::now() - Duration::from_secs(1),
            paused: false,
        }));
        wait_state(&rx, |s| matches!(s, PlayerState::Playing { .. }));
        let pos = fake.0.lock().unwrap().position;
        assert!(
            (Duration::from_millis(6_000)..Duration::from_millis(6_100)).contains(&pos),
            "{pos:?}"
        );
    }

    #[test]
    fn pauza_programata_pe_aceeasi_piesa_fara_reincarcare() {
        let (h, rx, fake) = start();
        let a = item("a");
        h.send(Command::Schedule(Scheduled {
            item: a.clone(),
            position_ms: 0,
            at: Instant::now(),
            paused: false,
        }));
        wait_state(&rx, |s| matches!(s, PlayerState::Playing { .. }));
        fake.0.lock().unwrap().position = Duration::from_millis(2_000);
        fake.0.lock().unwrap().loaded = None; // dacă s-ar reîncărca, s-ar vedea

        let at = Instant::now() + Duration::from_millis(80);
        h.send(Command::Schedule(Scheduled {
            item: a,
            position_ms: 2_010,
            at,
            paused: true,
        }));
        let (_, when) = wait_state(&rx, |s| matches!(s, PlayerState::Paused { .. }));
        assert!(when >= at);
        let s = fake.0.lock().unwrap();
        assert!(s.paused);
        assert!(s.loaded.is_none(), "aceeași piesă nu se reîncarcă");
        // 10 ms diferență: sub toleranță, deci fără seek.
        assert_eq!(s.position, Duration::from_millis(2_000));
    }

    #[test]
    fn prepare_incarca_in_pauza_si_raspunde() {
        let (h, rx, fake) = start();
        let a = item("a");
        h.send(Command::Prepare(a.clone()));
        let (state, _) = wait_state(&rx, |_| true);
        assert!(matches!(state, PlayerState::Paused { position_ms: 0, .. }));
        loop {
            match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
                AudioEvent::Prepared { track_id } => {
                    assert_eq!(track_id, a.id);
                    break;
                }
                AudioEvent::Position { .. } => {}
                other => panic!("{other:?}"),
            }
        }
        assert!(fake.0.lock().unwrap().paused, "nu pornește singură");
    }

    #[test]
    fn preincarca_piesa_urmatoare() {
        let (h, rx, fake) = start();
        let (a, b) = (item("a"), item("b"));
        h.send(Command::PlayQueue {
            items: vec![a, b.clone()],
            start: 0,
        });
        next_state(&rx);
        assert_eq!(fake.0.lock().unwrap().preloaded.as_ref(), Some(&b.path));
    }

    /// O „placă de sunet" care merge cu `skew` față de ceasul real
    /// (0.97 = cu 3% mai încet) și respectă viteza cerută.
    #[derive(Clone)]
    struct SkewOutput(Arc<Mutex<SkewState>>);

    struct SkewState {
        skew: f64,
        rate: f64,
        base: Duration,
        since: Option<Instant>,
        seeks: u32,
    }

    impl SkewOutput {
        fn new(skew: f64) -> Self {
            Self(Arc::new(Mutex::new(SkewState {
                skew,
                rate: 1.0,
                base: Duration::ZERO,
                since: None,
                seeks: 0,
            })))
        }
    }

    impl SkewState {
        fn pos(&self) -> Duration {
            self.base
                + self.since.map_or(Duration::ZERO, |t| {
                    t.elapsed().mul_f64(self.skew * self.rate)
                })
        }
        fn rebase(&mut self) {
            self.base = self.pos();
            if self.since.is_some() {
                self.since = Some(Instant::now());
            }
        }
    }

    impl Output for SkewOutput {
        fn load(&mut self, _p: &Path, paused: bool) -> Result<Option<Duration>, String> {
            let mut s = self.0.lock().unwrap();
            s.base = Duration::ZERO;
            s.rate = 1.0;
            s.since = (!paused).then(Instant::now);
            Ok(Some(Duration::from_secs(600)))
        }
        fn pause(&mut self) {
            let mut s = self.0.lock().unwrap();
            s.base = s.pos();
            s.since = None;
        }
        fn resume(&mut self) {
            let mut s = self.0.lock().unwrap();
            if s.since.is_none() {
                s.since = Some(Instant::now());
            }
        }
        fn stop(&mut self) {
            self.0.lock().unwrap().since = None;
        }
        fn seek(&mut self, p: Duration) -> Result<(), String> {
            let mut s = self.0.lock().unwrap();
            s.base = p;
            s.seeks += 1;
            if s.since.is_some() {
                s.since = Some(Instant::now());
            }
            Ok(())
        }
        fn set_volume(&mut self, _v: f32) {}
        fn set_speed(&mut self, rate: f64) {
            let mut s = self.0.lock().unwrap();
            s.rebase();
            s.rate = rate;
        }
        fn position(&self) -> Duration {
            self.0.lock().unwrap().pos()
        }
        fn is_finished(&self) -> bool {
            false
        }
    }

    fn reports(rx: &Receiver<AudioEvent>, for_how_long: Duration) -> Vec<SyncReport> {
        let end = Instant::now() + for_how_long;
        let mut out = vec![];
        while Instant::now() < end {
            if let Ok(AudioEvent::Sync(r)) = rx.recv_timeout(Duration::from_millis(50)) {
                out.push(r);
            }
        }
        out
    }

    #[test]
    fn drift_corectat_prin_viteza_cand_placa_merge_mai_incet() {
        // 3% mai încet: fără corecție ar rămâne în urmă 15 ms la fiecare 500 ms.
        let out = SkewOutput::new(0.97);
        let o = out.clone();
        let (h, rx, _t) = spawn(move || Ok(o));
        h.send(Command::SetDriftConfig(DriftConfig {
            max_rate_change: 0.05,
            ..DriftConfig::default()
        }));
        h.send(Command::Schedule(Scheduled {
            item: item("a"),
            position_ms: 0,
            at: Instant::now(),
            paused: false,
        }));
        let r = reports(&rx, Duration::from_millis(4_200));
        assert!(r.len() >= 6, "rapoarte la ~500 ms: {}", r.len());
        assert!(
            r.iter().any(|x| x.rate > 1.0),
            "a accelerat ca să recupereze"
        );
        // Diferența nu scapă de sub control și nu e nevoie de seek.
        let worst = r.iter().map(|x| x.drift_ms.abs()).fold(0.0, f64::max);
        assert!(worst < 60.0, "drift maxim {worst:.1} ms");
        assert!(r.iter().all(|x| !x.seeked));
        assert_eq!(out.0.lock().unwrap().seeks, 0);
    }

    #[test]
    fn drift_mare_face_seek() {
        let out = SkewOutput::new(1.0);
        let o = out.clone();
        let (h, rx, _t) = spawn(move || Ok(o));
        h.send(Command::Schedule(Scheduled {
            item: item("a"),
            position_ms: 0,
            at: Instant::now(),
            paused: false,
        }));
        thread::sleep(Duration::from_millis(1_100));
        // Un „sughiț" de sistem: playerul a rămas cu ~1 s în urmă.
        {
            let mut s = out.0.lock().unwrap();
            s.base = Duration::ZERO;
            s.since = Some(Instant::now());
        }
        let r = reports(&rx, Duration::from_millis(1_200));
        assert!(r.iter().any(|x| x.seeked), "{r:?}");
        let last = r.last().unwrap();
        assert!(last.drift_ms.abs() < 30.0, "după seek e la loc: {last:?}");
    }

    #[test]
    fn latenta_dispozitivului_muta_tinta_inainte() {
        let out = SkewOutput::new(1.0);
        let o = out.clone();
        let (h, rx, _t) = spawn(move || Ok(o));
        // Căști Bluetooth: 200 ms până ajunge sunetul la urechi.
        h.send(Command::SetLatency(200));
        h.send(Command::Schedule(Scheduled {
            item: item("a"),
            position_ms: 10_000,
            at: Instant::now(),
            paused: false,
        }));
        let r = reports(&rx, Duration::from_millis(1_200));
        let last = r.last().unwrap();
        assert_eq!(last.latency_ms, 200);
        // Playerul e cu ~200 ms înaintea liniei de timp, deci drift ~0.
        assert!(last.drift_ms.abs() < 30.0, "{last:?}");
        assert!(last.actual_ms > 10_000.0 + 200.0, "{last:?}");
    }

    #[test]
    fn dupa_pauza_si_reluare_nu_reapare_driftul() {
        let out = SkewOutput::new(1.0);
        let o = out.clone();
        let (h, rx, _t) = spawn(move || Ok(o));
        let a = item("a");
        let start = Instant::now();
        h.send(Command::Schedule(Scheduled {
            item: a.clone(),
            position_ms: 0,
            at: start,
            paused: false,
        }));
        thread::sleep(Duration::from_millis(700));
        // Pauză la poziția 700, apoi reluare după 1 s (ancora nouă: 700 de la „acum").
        h.send(Command::Schedule(Scheduled {
            item: a.clone(),
            position_ms: 700,
            at: Instant::now(),
            paused: true,
        }));
        thread::sleep(Duration::from_millis(1_000));
        h.send(Command::Schedule(Scheduled {
            item: a,
            position_ms: 700,
            at: Instant::now(),
            paused: false,
        }));
        let r = reports(&rx, Duration::from_millis(1_600));
        assert!(!r.is_empty());
        // Fără „moștenire" de drift din timpul pauzei.
        for x in &r {
            assert!(x.drift_ms.abs() < 30.0, "{x:?}");
            assert!(x.rate == 1.0, "nicio corecție necesară: {x:?}");
        }
    }
}
