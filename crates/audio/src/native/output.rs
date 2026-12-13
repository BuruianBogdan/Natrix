//! `NativeOutput`: motorul propriu, văzut de actor prin trăsătura `Output`.
//!
//! Leagă cele trei fire:
//! - firul actorului (aici): comenzi și calculul poziției;
//! - firul de decodare (`Feeder`): umple ring-ul;
//! - callback-ul plăcii de sunet (`Renderer`): golește ring-ul.
//!
//! **Poziția** vine din contorul de cadre REDATE de placă (`consumed`), nu
//! din ceas: se traduce în secunde din piesă cu punctele de control ale
//! firului de decodare (care știe exact viteza fiecărui bloc), apoi scădem
//! latența ieșirii raportată de cpal, ca să obținem ce se AUDE acum.

use super::device::{self, DeviceChoice, RunningDevice};
use super::feeder::{FeedCmd, FeedEvent, Feeder};
use super::renderer::{Renderer, Shared};
use super::voice_bus::{EchoReference, VoiceBus, VoiceSink};
use crate::Output;
use natrix_decode::SourceDecoder;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Cât audio decodat ținem în avans în ring.
const RING: Duration = Duration::from_millis(500);
/// Cât poate ține ring-ul clicurilor de calibrare.
const AUX_RING: Duration = Duration::from_secs(2);
/// Capacitatea ring-ului de voce. Firul de voce ține în el doar ~20–40 ms.
const VOICE_RING: Duration = Duration::from_millis(200);
/// Cât poate rămâne în urmă firul microfonului cu citirea referinței de ecou.
const REFERENCE_RING: Duration = Duration::from_millis(500);
/// Fără niciun callback atâta timp, considerăm placa pierdută (ex. după sleep).
const STALL: Duration = Duration::from_secs(3);
/// Cât de des reîncercăm o placă pierdută și verificăm dacă a revenit cea aleasă.
const RECOVER_INTERVAL: Duration = Duration::from_secs(1);
const PREFERRED_INTERVAL: Duration = Duration::from_secs(3);

/// O piesă în șirul de cadre: de unde începe și cum se traduc cadrele în poziție.
#[derive(Debug)]
struct Segment {
    seq: u64,
    path: PathBuf,
    start_index: u64,
    start_position: f64,
    /// (cadru, poziție în s) — crescătoare.
    checkpoints: VecDeque<(u64, f64)>,
    end_index: Option<u64>,
}

impl Segment {
    /// Poziția (s) corespunzătoare cadrului `index`.
    fn position_at(&self, index: u64) -> f64 {
        let mut prev = (self.start_index, self.start_position);
        for &(i, p) in &self.checkpoints {
            if index <= i {
                if i == prev.0 {
                    return p;
                }
                let f = (index.saturating_sub(prev.0)) as f64 / (i - prev.0) as f64;
                return prev.1 + f * (p - prev.1);
            }
            prev = (i, p);
        }
        prev.1
    }
}

/// Contoarele motorului.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineStats {
    pub device_rate: u32,
    /// Cadre redate de placă.
    pub consumed: u64,
    /// Cadre decodate în ring.
    pub produced: u64,
    pub flush_to: u64,
    /// Cadre lipsă (ring gol).
    pub underruns: u64,
    /// Cadrul la care a început piesa curentă (sau ultimul seek).
    pub current_start: Option<u64>,
}

pub struct NativeOutput {
    choice: DeviceChoice,
    shared: Arc<Shared>,
    commands: Sender<FeedCmd>,
    events: Receiver<FeedEvent>,
    feeder: Option<JoinHandle<()>>,
    device: Option<RunningDevice>,
    segments: VecDeque<Segment>,
    /// Piesa „curentă" pentru actor.
    current: Option<u64>,
    next_seq: u64,
    next_op: u64,
    /// O comandă (load/seek) trimisă, încă neconfirmată de firul de decodare:
    /// până atunci raportăm poziția cerută.
    pending: Option<(u64, f64)>,
    preloaded: Option<(PathBuf, Option<Duration>)>,
    volume: f32,
    speed: f64,
    gapless: bool,
    /// Ultima piesă încărcată, ca s-o putem relua după schimbarea plăcii de sunet.
    loaded: Option<PathBuf>,
    /// Piesa curentă n-a putut fi decodată: actorul trebuie să treacă mai departe.
    failed: bool,
    /// Prin el primește firul de voce ring-ul celei de-a doua intrări.
    voice_bus: VoiceBus,
    /// Placa aleasă lipsește și redăm pe cea implicită: o așteptăm să revină.
    fallback: bool,
    /// Ultima valoare a contorului de callback-uri și când s-a schimbat.
    heartbeat: (u64, Instant),
    next_recovery: Instant,
}

impl NativeOutput {
    /// Pornește motorul pe dispozitivul ales.
    pub fn open(choice: DeviceChoice) -> Result<Self, String> {
        Self::open_with_voice(choice, VoiceBus::default())
    }

    /// Ca `open`, cu legătura prin care vocea intră în mixer.
    pub fn open_with_voice(choice: DeviceChoice, voice_bus: VoiceBus) -> Result<Self, String> {
        let rate = device::device_rate(&choice)?;
        let shared = Arc::new(Shared::new(rate));
        let frames = |d: Duration| (d.as_secs_f64() * rate as f64) as usize * 2;
        let (music_tx, music_rx) = rtrb::RingBuffer::new(frames(RING));
        let (aux_tx, aux_rx) = rtrb::RingBuffer::new(frames(AUX_RING));
        let (voice_tx, voice_rx) = rtrb::RingBuffer::new(frames(VOICE_RING));
        let (ref_tx, ref_rx) = rtrb::RingBuffer::new(frames(REFERENCE_RING) / 2);
        let renderer = Renderer::new(
            music_rx,
            aux_rx,
            voice_rx,
            ref_tx,
            voice_bus.mix().clone(),
            shared.clone(),
        );
        let fallback = !device::is_preferred_present(&choice);
        let device = device::start(&choice, renderer, shared.clone())?;
        voice_bus.offer(
            VoiceSink::new(voice_tx, rate),
            EchoReference::new(ref_rx, rate),
        );

        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        let feeder = Feeder::new(music_tx, aux_tx, shared.clone(), evt_tx);
        let thread = std::thread::Builder::new()
            .name("natrix-decode".into())
            .spawn(move || feeder.run(cmd_rx))
            .map_err(|e| e.to_string())?;

        tracing::info!(rate, "motor audio propriu pornit ({choice:?})");
        Ok(Self {
            choice,
            shared,
            commands: cmd_tx,
            events: evt_rx,
            feeder: Some(thread),
            device: Some(device),
            segments: VecDeque::new(),
            current: None,
            next_seq: 1,
            next_op: 1,
            pending: None,
            preloaded: None,
            volume: 1.0,
            speed: 1.0,
            gapless: false,
            loaded: None,
            failed: false,
            voice_bus,
            fallback,
            heartbeat: (0, Instant::now()),
            next_recovery: Instant::now() + PREFERRED_INTERVAL,
        })
    }

    /// Placa de sunet implicită a sistemului.
    pub fn open_default() -> Result<Self, String> {
        Self::open(DeviceChoice::System(None))
    }

    pub fn device_rate(&self) -> u32 {
        self.shared.device_rate
    }

    /// Contoarele motorului (pentru teste și diagnostic).
    pub fn stats(&self) -> EngineStats {
        EngineStats {
            device_rate: self.shared.device_rate,
            consumed: self.shared.consumed.load(Ordering::Acquire),
            produced: self.shared.produced.load(Ordering::Acquire),
            flush_to: self.shared.flush_to.load(Ordering::Acquire),
            underruns: self.shared.underruns.load(Ordering::Relaxed),
            current_start: self
                .current
                .and_then(|c| self.segment(c))
                .map(|s| s.start_index),
        }
    }

    fn send(&self, cmd: FeedCmd) {
        let _ = self.commands.send(cmd);
    }

    /// Preia evenimentele firului de decodare.
    fn drain_events(&mut self) {
        while let Ok(e) = self.events.try_recv() {
            match e {
                FeedEvent::Started {
                    seq,
                    op,
                    path,
                    start_index,
                    position,
                } => {
                    // Un seek în aceeași piesă înlocuiește segmentul ei.
                    self.segments.retain(|s| s.seq != seq);
                    self.segments.push_back(Segment {
                        seq,
                        path,
                        start_index,
                        start_position: position,
                        checkpoints: VecDeque::new(),
                        end_index: None,
                    });
                    if self.pending.is_some_and(|(o, _)| o == op) {
                        self.pending = None;
                    }
                }
                FeedEvent::Checkpoint {
                    seq,
                    index,
                    position,
                } => {
                    if let Some(s) = self.segments.iter_mut().rev().find(|s| s.seq == seq) {
                        s.checkpoints.push_back((index, position));
                    }
                }
                FeedEvent::Ended { seq, end_index } => {
                    if let Some(s) = self.segments.iter_mut().rev().find(|s| s.seq == seq) {
                        s.end_index = Some(end_index);
                    }
                }
                FeedEvent::Error { message } => {
                    tracing::warn!("decodare: {message}");
                    self.pending = None;
                    self.failed = true;
                }
            }
        }
        // Păstrăm doar ce mai poate conta: segmentul curent și ce urmează,
        // plus punctele de control încă neredate.
        let consumed = self.shared.consumed.load(Ordering::Acquire);
        let keep_from =
            consumed.saturating_sub(self.latency_frames() + self.shared.device_rate as u64);
        if let Some(cur) = self.current {
            while self.segments.len() > 1 && self.segments.front().is_some_and(|s| s.seq != cur) {
                self.segments.pop_front();
            }
        }
        for s in &mut self.segments {
            while s.checkpoints.len() > 2 && s.checkpoints[1].0 < keep_from {
                let (i, p) = s.checkpoints.pop_front().unwrap();
                s.start_index = i;
                s.start_position = p;
            }
        }
    }

    fn latency_frames(&self) -> u64 {
        (self.shared.latency().as_secs_f64() * self.shared.device_rate as f64) as u64
    }

    fn segment(&self, seq: u64) -> Option<&Segment> {
        self.segments.iter().rev().find(|s| s.seq == seq)
    }

    /// Latența ieșirii raportată de sistem (buffer + dispozitiv).
    pub fn latency(&self) -> Duration {
        self.shared.latency()
    }

    fn rebuild(&mut self, choice: DeviceChoice) -> Result<(), String> {
        let resume = self.loaded.clone().map(|p| {
            (
                p,
                self.position(),
                self.shared.paused.load(Ordering::Relaxed),
            )
        });
        let fresh = Self::open_with_voice(choice, self.voice_bus.clone())?;
        let old = std::mem::replace(self, fresh);
        let (volume, speed, gapless) = (old.volume, old.speed, old.gapless);
        drop(old);
        self.set_volume(volume);
        self.set_speed(speed);
        self.set_gapless(gapless);
        if let Some((path, position, paused)) = resume {
            self.load(&path, true)?;
            self.seek(position)?;
            if !paused {
                self.resume();
            }
        }
        Ok(())
    }
}

impl NativeOutput {
    /// Repară singur ieșirea audio: dacă placa a dispărut (căști scoase) trece
    /// pe cea implicită și continuă de la aceeași poziție; când placa aleasă
    /// revine, se întoarce pe ea.
    fn recover(&mut self) {
        let now = Instant::now();
        let callbacks = self.shared.callbacks.load(Ordering::Relaxed);
        if callbacks != self.heartbeat.0 {
            self.heartbeat = (callbacks, now);
        }
        if now < self.next_recovery {
            return;
        }
        let dead = self.shared.lost.load(Ordering::Relaxed) || now - self.heartbeat.1 > STALL;
        let returned = !dead && self.fallback && device::is_preferred_present(&self.choice);
        self.next_recovery = now
            + if dead || !self.fallback {
                RECOVER_INTERVAL
            } else {
                PREFERRED_INTERVAL
            };
        if !dead && !returned {
            return;
        }
        tracing::info!(
            "placa de sunet {}; redeschid ieșirea",
            if dead {
                "a dispărut"
            } else {
                "aleasă a revenit"
            }
        );
        if let Err(e) = self.rebuild(self.choice.clone()) {
            // Reîncercăm peste o secundă, până apare o placă.
            tracing::warn!("ieșirea audio: {e}");
            self.next_recovery = Instant::now() + RECOVER_INTERVAL;
        }
    }
}

impl Drop for NativeOutput {
    fn drop(&mut self) {
        let _ = self.commands.send(FeedCmd::Shutdown);
        if let Some(t) = self.feeder.take() {
            let _ = t.join();
        }
        self.device.take();
    }
}

impl Output for NativeOutput {
    fn load(&mut self, path: &Path, paused: bool) -> Result<Option<Duration>, String> {
        self.drain_events();
        self.shared.paused.store(paused, Ordering::Relaxed);
        self.loaded = Some(path.to_owned());
        self.failed = false;

        // Gapless: piesa a fost deja legată de cea curentă de firul de
        // decodare (același fișier, imediat după): o adoptăm, fără flush.
        let adopted = self.current.and_then(|cur| {
            let pos = self.segments.iter().position(|s| s.seq == cur)?;
            let next = self.segments.get(pos + 1)?;
            (next.path == path).then_some(next.seq)
        });
        if let Some(seq) = adopted {
            self.current = Some(seq);
            let duration = self.preloaded.take().and_then(|(_, d)| d);
            return Ok(duration);
        }

        let seq = self.next_seq;
        self.next_seq += 1;
        let op = self.next_op;
        self.next_op += 1;
        self.current = Some(seq);
        self.pending = Some((op, 0.0));
        if let Some((p, duration)) = self.preloaded.take()
            && p == path
        {
            self.send(FeedCmd::LoadPreloaded {
                seq,
                op,
                path: path.to_owned(),
            });
            return Ok(duration);
        }
        let decoder = SourceDecoder::open(path).map_err(|e| e.to_string())?;
        let duration = decoder.duration();
        self.send(FeedCmd::Load {
            seq,
            op,
            path: path.to_owned(),
            decoder: Box::new(decoder),
        });
        Ok(duration)
    }

    fn preload(&mut self, path: &Path) {
        if self.preloaded.as_ref().is_some_and(|(p, _)| p == path) {
            return;
        }
        // Deschiderea (probarea formatului) o facem acum, ca trecerea să fie instantă.
        match SourceDecoder::open(path) {
            Ok(decoder) => {
                self.preloaded = Some((path.to_owned(), decoder.duration()));
                self.send(FeedCmd::Preload {
                    path: path.to_owned(),
                    decoder: Box::new(decoder),
                });
            }
            Err(e) => tracing::debug!("preîncărcare eșuată pentru {}: {e}", path.display()),
        }
    }

    fn pause(&mut self) {
        self.shared.paused.store(true, Ordering::Relaxed);
    }

    fn resume(&mut self) {
        self.shared.paused.store(false, Ordering::Relaxed);
    }

    fn stop(&mut self) {
        self.shared.paused.store(true, Ordering::Relaxed);
        self.send(FeedCmd::Stop);
        self.current = None;
        self.pending = None;
        self.loaded = None;
    }

    fn seek(&mut self, position: Duration) -> Result<(), String> {
        let op = self.next_op;
        self.next_op += 1;
        self.pending = Some((op, position.as_secs_f64()));
        self.send(FeedCmd::Seek { op, position });
        Ok(())
    }

    fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        self.shared.set_volume(self.volume);
    }

    fn position(&self) -> Duration {
        // `position` primește `&self`; evenimentele noi le citim la
        // următoarea comandă / tick (actorul le cheamă des).
        if let Some((_, p)) = self.pending {
            return Duration::from_secs_f64(p.max(0.0));
        }
        let Some(seg) = self.current.and_then(|c| self.segment(c)) else {
            return Duration::ZERO;
        };
        let consumed = self.shared.consumed.load(Ordering::Acquire);
        // Ce se AUDE acum a fost dat plăcii cu „latența" în urmă.
        let heard = consumed
            .saturating_sub(self.latency_frames())
            .max(seg.start_index);
        let end = seg.end_index.unwrap_or(u64::MAX);
        Duration::from_secs_f64(seg.position_at(heard.min(end)).max(0.0))
    }

    fn is_finished(&self) -> bool {
        if self.failed {
            return true;
        }
        if self.pending.is_some() {
            return false;
        }
        let Some(seg) = self.current.and_then(|c| self.segment(c)) else {
            return false;
        };
        seg.end_index
            .is_some_and(|end| self.shared.consumed.load(Ordering::Acquire) >= end)
    }

    fn set_speed(&mut self, rate: f64) {
        if (rate - self.speed).abs() > 1e-9 {
            self.speed = rate;
            self.send(FeedCmd::SetSpeed(rate));
        }
    }

    fn play_click(&mut self, delay: Duration) {
        self.send(FeedCmd::Click(Instant::now() + delay));
    }

    fn set_gapless(&mut self, gapless: bool) {
        if gapless != self.gapless {
            self.gapless = gapless;
            self.send(FeedCmd::SetGapless(gapless));
        }
    }

    fn output_latency(&self) -> Duration {
        self.shared.latency()
    }

    fn set_device(&mut self, name: Option<String>) -> Result<(), String> {
        let choice = match &self.choice {
            DeviceChoice::Fake { .. } => self.choice.clone(),
            DeviceChoice::System(_) => DeviceChoice::System(name),
        };
        self.rebuild(choice)
    }

    fn tick(&mut self) {
        self.recover();
        self.drain_events();
    }
}
