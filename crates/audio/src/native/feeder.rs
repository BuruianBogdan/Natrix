//! Firul de decodare („feeder"): citește fișierul, îl aduce la stereo, îl
//! convertește cu `rubato` la rata plăcii de sunet (și la viteza cerută de
//! corecția de drift) și umple ring buffer-ul din care citește callback-ul.
//!
//! Aici avem voie să alocăm, să citim de pe disc, să așteptăm: e un fir
//! obișnuit. Ce nu avem voie: să lăsăm ring-ul să se golească. De aceea
//! păstrăm în ring ~0,5 s de audio decodat în avans.
//!
//! Firul ține „ceasul de cadre" (`Shared::produced`) și trimite motorului
//! evenimente: unde începe o piesă în șirul de cadre (`Started`), puncte de
//! control „cadrul N corespunde secundei T din piesă" (`Checkpoint`) și
//! unde se termină (`Ended`). Din ele, motorul traduce contorul de cadre
//! redate de placă în poziția exactă din piesă, chiar cu viteză variabilă.

use super::renderer::Shared;
use natrix_decode::SourceDecoder;
use rtrb::Producer;
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Adjustable, Async, FixedAsync, Indexing, Resampler, SincInterpolationParameters,
    SincInterpolationType, WindowFunction,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// Cadre de intrare procesate o dată de resampler.
const CHUNK: usize = 1024;
/// Viteza poate varia cel mult ±10% față de normal (drift-ul folosește ±2%).
const MAX_RELATIVE: f64 = 1.1;
/// Clicul de metronom: 40 ms de ton la 1 kHz.
const CLICK: Duration = Duration::from_millis(40);

/// Comenzi de la motor către firul de decodare.
pub enum FeedCmd {
    /// Piesă nouă (sau aceeași, de la capăt): aruncă tot ce era în ring.
    Load {
        seq: u64,
        op: u64,
        path: PathBuf,
        decoder: Box<SourceDecoder>,
    },
    /// Folosește piesa deschisă dinainte cu `Preload` (dacă e aceeași cale).
    LoadPreloaded {
        seq: u64,
        op: u64,
        path: PathBuf,
    },
    /// Piesa care urmează (deschisă dinainte; legată fără pauză dacă `gapless`).
    Preload {
        path: PathBuf,
        decoder: Box<SourceDecoder>,
    },
    Seek {
        op: u64,
        position: Duration,
    },
    /// Viteza de redare (1.0 = normal), aplicată lin de resampler.
    SetSpeed(f64),
    /// În coada locală piesele se leagă singure; în cameră, nu (serverul decide).
    SetGapless(bool),
    /// Un clic de metronom care trebuie AUZIT la momentul dat.
    Click(Instant),
    Stop,
    Shutdown,
}

/// Evenimente de la firul de decodare către motor.
#[derive(Debug, Clone, PartialEq)]
pub enum FeedEvent {
    /// Piesa `seq` începe la cadrul `start_index`, de la poziția `position`
    /// (s). `op` leagă evenimentul de comanda care l-a cerut (0 = gapless).
    Started {
        seq: u64,
        op: u64,
        path: PathBuf,
        start_index: u64,
        position: f64,
    },
    /// Cadrul `index` corespunde poziției `position` (s) din piesa `seq`.
    Checkpoint {
        seq: u64,
        index: u64,
        position: f64,
    },
    /// Piesa `seq` se termină la cadrul `end_index`.
    Ended {
        seq: u64,
        end_index: u64,
    },
    Error {
        message: String,
    },
}

/// Piesa care se decodează acum.
struct Stream {
    seq: u64,
    path: PathBuf,
    decoder: Box<SourceDecoder>,
    resampler: Async<f32>,
    /// Cadre stereo decodate care așteaptă resampler-ul.
    input: Vec<f32>,
    output: Vec<f32>,
    /// Poziția (s) a următorului cadru de ieșire.
    position: f64,
    /// Cadre de ieșire de aruncat (întârzierea internă a resampler-ului).
    trim: usize,
    input_done: bool,
    /// Lungimea piesei în secunde, aflată când se termină decodarea.
    source_end: Option<f64>,
    /// Câte cadre de intrare (sursă) am dat resampler-ului, de la poziția de start.
    input_frames: u64,
    start_position: f64,
}

pub struct Feeder {
    music: Producer<f32>,
    aux: Producer<f32>,
    shared: Arc<Shared>,
    events: Sender<FeedEvent>,
    current: Option<Stream>,
    next: Option<(PathBuf, Box<SourceDecoder>)>,
    gapless: bool,
    speed: f64,
    clicks: Vec<Instant>,
    /// ID-uri pentru piesele pornite automat (gapless), distincte de cele ale motorului.
    auto_seq: u64,
}

impl Feeder {
    pub fn new(
        music: Producer<f32>,
        aux: Producer<f32>,
        shared: Arc<Shared>,
        events: Sender<FeedEvent>,
    ) -> Self {
        Self {
            music,
            aux,
            shared,
            events,
            current: None,
            next: None,
            gapless: false,
            speed: 1.0,
            clicks: Vec::new(),
            auto_seq: 1 << 48,
        }
    }

    /// Bucla firului: comenzi + umplerea ring-ului.
    pub fn run(mut self, commands: Receiver<FeedCmd>) {
        loop {
            // Lucrăm cât avem ce face; când ring-ul e plin (sau n-avem
            // piesă), așteptăm puțin o comandă.
            let busy = self.pump();
            // Cu 0,5 s în ring, o verificare la 10 ms e mai mult decât suficientă.
            let wait = if busy {
                Duration::ZERO
            } else {
                Duration::from_millis(10)
            };
            match commands.recv_timeout(wait) {
                Ok(FeedCmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(cmd) => {
                    self.handle(cmd);
                    // Golim rapid și restul comenzilor sosite.
                    while let Ok(cmd) = commands.try_recv() {
                        if matches!(cmd, FeedCmd::Shutdown) {
                            return;
                        }
                        self.handle(cmd);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    pub fn handle(&mut self, cmd: FeedCmd) {
        match cmd {
            FeedCmd::Load {
                seq,
                op,
                path,
                decoder,
            } => self.start(seq, op, path, decoder, 0.0, true),
            FeedCmd::LoadPreloaded { seq, op, path } => match self.next.take() {
                Some((p, decoder)) if p == path => self.start(seq, op, path, decoder, 0.0, true),
                other => {
                    self.next = other;
                    match SourceDecoder::open(&path) {
                        Ok(d) => self.start(seq, op, path, Box::new(d), 0.0, true),
                        Err(e) => self.error(format!("{}: {e}", path.display())),
                    }
                }
            },
            FeedCmd::Preload { path, decoder } => self.next = Some((path, decoder)),
            FeedCmd::Seek { op, position } => self.seek(op, position),
            FeedCmd::SetSpeed(speed) => {
                self.speed = speed;
                if let Some(s) = &mut self.current {
                    // `ramp = true`: rubato schimbă rata treptat pe durata
                    // următorului bloc, deci fără salturi audibile.
                    let _ = s.resampler.set_resample_ratio_relative(1.0 / speed, true);
                }
            }
            FeedCmd::SetGapless(g) => self.gapless = g,
            FeedCmd::Click(at) => self.clicks.push(at),
            FeedCmd::Stop => {
                self.current = None;
                self.shared.feeding.store(false, Ordering::Relaxed);
                self.flush();
            }
            FeedCmd::Shutdown => {}
        }
    }

    /// Tot ce e în ring acum devine „vechi": callback-ul îl va arunca.
    fn flush(&mut self) {
        let produced = self.shared.produced.load(Ordering::Relaxed);
        self.shared.flush_to.store(produced, Ordering::Release);
    }

    fn error(&self, message: String) {
        let _ = self.events.send(FeedEvent::Error { message });
    }

    fn start(
        &mut self,
        seq: u64,
        op: u64,
        path: PathBuf,
        decoder: Box<SourceDecoder>,
        position: f64,
        flush: bool,
    ) {
        if flush {
            self.flush();
        }
        let ratio = self.shared.device_rate as f64 / decoder.sample_rate() as f64;
        let resampler = match make_resampler(ratio, self.speed) {
            Ok(r) => r,
            Err(e) => return self.error(e),
        };
        let trim = resampler.output_delay();
        let start_index = self.shared.produced.load(Ordering::Relaxed);
        let _ = self.events.send(FeedEvent::Started {
            seq,
            op,
            path: path.clone(),
            start_index,
            position,
        });
        self.shared.feeding.store(true, Ordering::Relaxed);
        self.current = Some(Stream {
            seq,
            path,
            decoder,
            resampler,
            input: Vec::with_capacity(CHUNK * 4),
            output: Vec::new(),
            position,
            trim,
            input_done: false,
            source_end: None,
            input_frames: 0,
            start_position: position,
        });
    }

    fn seek(&mut self, op: u64, position: Duration) {
        let Some(mut s) = self.current.take() else {
            return;
        };
        let actual = match s.decoder.seek(position) {
            Ok(p) => p.as_secs_f64(),
            Err(e) => {
                self.error(e.to_string());
                // Seek eșuat: continuăm de unde eram.
                self.current = Some(s);
                return;
            }
        };
        let (seq, path) = (s.seq, s.path.clone());
        self.start(seq, op, path, s.decoder, actual, true);
    }

    /// O rundă de lucru. Întoarce `true` dacă a mai rămas de făcut imediat.
    pub fn pump(&mut self) -> bool {
        self.schedule_clicks();
        let Some(s) = self.current.as_mut() else {
            return false;
        };
        // Câte cadre de ieșire încap acum în ring.
        let room = self.music.slots() / 2;
        let max_out = s.resampler.output_frames_max();
        if room < max_out {
            return false;
        }

        // 1. Decodăm până avem un bloc de intrare (sau până la finalul fișierului).
        let need = s.resampler.input_frames_next();
        while s.input.len() / 2 < need && !s.input_done {
            match s.decoder.next_block() {
                Some(block) => push_stereo(&mut s.input, block.samples, block.channels.max(1)),
                None => {
                    s.input_done = true;
                    let total = s.start_position
                        + (s.input_frames as f64 + (s.input.len() / 2) as f64)
                            / s.decoder.sample_rate() as f64;
                    s.source_end = Some(total);
                }
            }
        }

        // 2. Resampling (la final, blocul parțial e completat cu liniște).
        let available = s.input.len() / 2;
        let partial = (available < need).then_some(available);
        if s.output.len() < max_out * 2 {
            s.output.resize(max_out * 2, 0.0);
        }
        let speed_before = self.speed;
        let (used, produced) = {
            // La final, `partial_len` spune câte cadre reale sunt (poate 0);
            // rubato completează cu liniște, ca să golească și „coada" sa.
            let input =
                InterleavedSlice::new(&s.input[..], 2, available).expect("buffer de intrare");
            let mut out =
                InterleavedSlice::new_mut(&mut s.output[..], 2, max_out).expect("buffer de ieșire");
            let indexing = Indexing {
                input_offset: 0,
                output_offset: 0,
                partial_len: partial,
                active_channels_mask: None,
            };
            match s
                .resampler
                .process_into_buffer(&input, &mut out, Some(&indexing))
            {
                Ok(r) => r,
                Err(e) => {
                    let message = e.to_string();
                    self.error(message);
                    return self.finish_current();
                }
            }
        };
        let used_real = used.min(available);
        s.input.drain(..used_real * 2);
        s.input_frames += used_real as u64;

        // 3. Aruncăm întârzierea internă a resampler-ului (începutul piesei
        //    trebuie să fie primul eșantion real, nu liniște).
        let mut frames = &s.output[..produced * 2];
        let skip = s.trim.min(produced);
        s.trim -= skip;
        frames = &frames[skip * 2..];

        // 4. La final: tăiem exact la lungimea piesei (fără liniștea de umplutură).
        let step = speed_before / self.shared.device_rate as f64;
        let mut n = frames.len() / 2;
        let mut ended = false;
        if let Some(end) = s.source_end {
            let left = ((end - s.position) / step).round().max(0.0) as usize;
            if left <= n {
                n = left;
                ended = true;
            }
        }
        if n > 0 {
            let (written, _) = self.music.push_partial_slice(&frames[..n * 2]);
            debug_assert_eq!(written.len(), n * 2);
            let index = self.shared.produced.fetch_add(n as u64, Ordering::Release) + n as u64;
            s.position += n as f64 * step;
            let _ = self.events.send(FeedEvent::Checkpoint {
                seq: s.seq,
                index,
                position: s.position,
            });
        }
        if ended || (s.input_done && s.input.is_empty() && produced == 0) {
            return self.finish_current();
        }
        true
    }

    /// Piesa curentă s-a terminat: anunțăm și, în modul gapless, legăm
    /// imediat piesa următoare (primul ei cadru vine exact după ultimul).
    fn finish_current(&mut self) -> bool {
        let Some(s) = self.current.take() else {
            return false;
        };
        self.shared.feeding.store(false, Ordering::Relaxed);
        let end_index = self.shared.produced.load(Ordering::Relaxed);
        let _ = self.events.send(FeedEvent::Ended {
            seq: s.seq,
            end_index,
        });
        if self.gapless
            && let Some((path, decoder)) = self.next.take()
        {
            self.auto_seq += 1;
            let seq = self.auto_seq;
            self.start(seq, 0, path, decoder, 0.0, false);
            return true;
        }
        false
    }

    /// Scrie clicurile de metronom în a doua intrare a mixerului, astfel
    /// încât să se AUDĂ la momentul cerut (ținând cont de latența ieșirii).
    fn schedule_clicks(&mut self) {
        if self.clicks.is_empty() {
            return;
        }
        let now = Instant::now();
        let rate = self.shared.device_rate as f64;
        let latency = self.shared.latency();
        let queued = (self.aux.buffer().capacity() - self.aux.slots()) / 2;
        let mut i = 0;
        while i < self.clicks.len() {
            let at = self.clicks[i];
            // Îl scriem cu ~200 ms înainte; până atunci îl ținem.
            if at.saturating_duration_since(now) > Duration::from_millis(200) {
                i += 1;
                continue;
            }
            let until = at.saturating_duration_since(now).saturating_sub(latency);
            let silence = ((until.as_secs_f64() * rate) as usize).saturating_sub(queued);
            let click = (CLICK.as_secs_f64() * rate) as usize;
            if self.aux.slots() / 2 >= silence + click {
                for _ in 0..silence * 2 {
                    let _ = self.aux.push(0.0);
                }
                for k in 0..click {
                    let t = k as f64 / rate;
                    // Fereastră scurtă la capete: clicul nu „pocnește".
                    let env = (k.min(click - k) as f64 / (0.002 * rate)).min(1.0);
                    let v = ((t * 1000.0 * std::f64::consts::TAU).sin() * 0.25 * env) as f32;
                    let _ = self.aux.push(v);
                    let _ = self.aux.push(v);
                }
            }
            self.clicks.swap_remove(i);
        }
    }
}

/// Resampler-ul: sinc cu 64 de coeficienți și interpolare liniară între
/// punctele tabelei (supraeșantionată de 128 de ori). Am măsurat variantele
/// (CPU dintr-un nucleu, redând AAC la 48 kHz): sinc 128 + cubic 2,6%,
/// sinc 64 + cubic 1,9%, sinc 64 + liniar 1,5%, rodio 1,3%. Varianta aleasă
/// e aproape la fel de ieftină ca rodio, dar e un filtru „adevărat" (fără
/// aliasing audibil la frecvențe înalte, spre deosebire de interpolarea
/// liniară simplă din rodio). Viteza e ajustabilă ±10%.
fn make_resampler(ratio: f64, speed: f64) -> Result<Async<f32>, String> {
    let params = SincInterpolationParameters::new(64, WindowFunction::BlackmanHarris2)
        .f_cutoff(0.925)
        .oversampling_factor(128)
        .interpolation(SincInterpolationType::Linear);
    let mut r = Async::<f32>::new_sinc(ratio, MAX_RELATIVE, &params, CHUNK, 2, FixedAsync::Input)
        .map_err(|e| format!("nu pot crea resampler-ul: {e}"))?;
    if (speed - 1.0).abs() > 1e-9 {
        r.set_resample_ratio_relative(1.0 / speed, false)
            .map_err(|e| e.to_string())?;
    }
    Ok(r)
}

/// Adaugă un bloc decodat ca stereo: mono → dublat, peste 2 canale → primele două.
fn push_stereo(dst: &mut Vec<f32>, block: &[f32], channels: usize) {
    match channels {
        1 => {
            for &x in block {
                dst.push(x);
                dst.push(x);
            }
        }
        2 => dst.extend_from_slice(block),
        n => {
            for frame in block.chunks_exact(n) {
                dst.push(frame[0]);
                dst.push(frame[1]);
            }
        }
    }
}
