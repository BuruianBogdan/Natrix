//! Actorul audio: firul care primește comenzi și trimite evenimente.

use crate::{Output, PlayerState};
use canario_core::TrackId;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Cât de des trimitem poziția către UI (4 Hz).
const POSITION_INTERVAL: Duration = Duration::from_millis(250);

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
    /// Oprește firul audio.
    Shutdown,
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
        .name("canario-audio".into())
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
        }
    }

    /// Bucla principală. `recv_timeout` ne trezește și când nu vin comenzi,
    /// ca să trimitem poziția și să observăm sfârșitul piesei.
    fn run(mut self, commands: Receiver<Command>) {
        loop {
            match commands.recv_timeout(POSITION_INTERVAL / 5) {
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
            Command::Play(item) => self.play_queue(vec![item], 0),
            Command::PlayQueue { items, start } => self.play_queue(items, start),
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
            Command::Stop => self.stop(),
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
            Command::Shutdown => {} // tratat în `run`
        }
    }

    /// Apelat periodic: sfârșit de piesă + trimiterea poziției.
    fn tick(&mut self) {
        let Some(i) = self.current else { return };
        if self.paused {
            return;
        }
        if self.output.is_finished() {
            let id = self.queue[i].id;
            self.emit(AudioEvent::TrackEnded { track_id: id });
            self.advance_from(i + 1);
        } else if self.last_position_sent.elapsed() >= POSITION_INTERVAL {
            self.emit_position();
        }
    }

    fn play_queue(&mut self, items: Vec<QueueItem>, start: usize) {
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
        let item = self.queue[index].clone();
        match self.output.load(&item.path) {
            Ok(duration) => {
                self.current = Some(index);
                self.paused = false;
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
    }

    #[derive(Clone, Default)]
    struct FakeOutput(Arc<Mutex<FakeState>>);

    impl Output for FakeOutput {
        fn load(&mut self, path: &Path) -> Result<Option<Duration>, String> {
            if path.to_string_lossy().contains("stricat") {
                return Err("fișier corupt".into());
            }
            let mut s = self.0.lock().unwrap();
            s.loaded = Some(path.to_owned());
            s.paused = false;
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
}
