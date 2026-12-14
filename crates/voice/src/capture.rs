//! Microfonul: captură pe un fir propriu.
//!
//! ```text
//! callback cpal ──ring lock-free──► fir „natrix-voice-mic": 48 kHz mono,
//! (doar copiază)                    cadre de 20 ms, poartă, Opus ──► QUIC
//! ```
//!
//! Callback-ul plăcii de sunet rulează în timp real: nu alocă, nu blochează și
//! nu folosește lacăte, doar pune eșantioanele în ring. Tot ce e „scump"
//! (resampling, Opus) se face pe firul nostru.

use crate::controls::VoiceControls;
use crate::permission;
use crate::process::Processor;
use crate::resample::Resampler;
use crate::transmit::{PacketNumbers, Transmitter};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SizedSample};
use natrix_audio::VoiceBus;
use natrix_protocol::voice::{VOICE_FRAME, VOICE_RATE};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Generator de sunet pentru microfonul fals: (indexul eșantionului) → valoare.
pub type FakeMic = Arc<dyn Fn(u64) -> f32 + Send + Sync>;

/// De unde vine vocea.
#[derive(Clone)]
pub enum InputChoice {
    /// Microfonul real; `None` = cel implicit al sistemului.
    System(Option<String>),
    /// Microfon simulat (48 kHz, în timp real), pentru teste și măsurători.
    Fake(FakeMic),
}

/// O „voce" sintetică: silabe pe 150 Hz cu armonice, fraze de ~2,4 s și pauze
/// de ~1,6 s, ca într-o conversație. Pentru măsurători fără microfon real.
pub fn fake_speech() -> FakeMic {
    Arc::new(|n| {
        let i = n % 192_000; // ciclu de 4 s
        if i >= 115_200 {
            return 0.0;
        }
        let w = |f: f32| (i as f32 / VOICE_RATE as f32 * f * std::f32::consts::TAU).sin();
        let voice = w(150.0) + 0.6 * w(300.0) + 0.4 * w(750.0) + 0.2 * w(1_500.0);
        voice * 0.08 * (0.6 + 0.4 * w(4.0))
    })
}

/// Numele microfoanelor (pentru lista din setări).
pub fn input_devices() -> Vec<String> {
    cpal::default_host()
        .input_devices()
        .map(|devs| {
            devs.filter_map(|d| d.description().ok().map(|d| d.name().to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// Anunță că microfonul nu merge (`Some(motiv)`) sau merge din nou (`None`).
pub type OnMicError = Box<dyn FnMut(Option<String>) + Send>;

/// Primește fiecare pachet gata de trimis.
pub type OnPacket = Box<dyn FnMut(&[u8]) + Send>;

/// Ce face firul de captură cu rezultatele.
pub struct CaptureSink {
    /// Un pachet gata de trimis.
    pub packet: OnPacket,
    /// A început / s-a terminat o frază.
    pub speaking: Box<dyn FnMut(bool) + Send>,
    /// Microfonul nu merge (`Some(motiv)`) sau merge din nou (`None`).
    pub error: OnMicError,
}

/// Captura pornită. La drop se oprește (firul se termină în cel mult ~20 ms).
pub struct Capture {
    stop: Arc<AtomicBool>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

impl Capture {
    pub fn start(
        input: InputChoice,
        bitrate: i32,
        controls: Arc<VoiceControls>,
        bus: VoiceBus,
        sink: CaptureSink,
        numbers: PacketNumbers,
        testing: bool,
    ) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let mut transmitter = Transmitter::new(bitrate, numbers)?;
        if testing {
            transmitter = transmitter.for_test();
        }
        std::thread::Builder::new()
            .name("natrix-voice-mic".into())
            .spawn(move || {
                let mut worker = Worker {
                    transmitter,
                    processor: Processor::new(bus),
                    controls,
                    sink,
                    stop: stopped,
                };
                match input {
                    InputChoice::System(name) => worker.run_system(name.as_deref()),
                    InputChoice::Fake(mic) => worker.run_fake(&mic),
                }
                worker.controls.reset_meter();
            })
            .map_err(|e| format!("nu pot porni firul microfonului: {e}"))?;
        Ok(Self { stop })
    }
}

struct Worker {
    transmitter: Transmitter,
    processor: Processor,
    controls: Arc<VoiceControls>,
    sink: CaptureSink,
    stop: Arc<AtomicBool>,
}

/// După cât timp reîncercăm un microfon care nu merge (ex. deconectat).
const REOPEN_DELAY: Duration = Duration::from_secs(1);

impl Worker {
    fn stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }

    fn frame(&mut self, pcm: &mut [f32; VOICE_FRAME]) {
        self.processor.process(pcm, &self.controls);
        let changed = self
            .transmitter
            .frame(pcm, &self.controls, &mut *self.sink.packet);
        if let Some(on) = changed {
            (self.sink.speaking)(on);
        }
    }

    fn run_fake(&mut self, mic: &FakeMic) {
        let mut pcm = [0.0f32; VOICE_FRAME];
        let mut next = Instant::now();
        let mut n = 0u64;
        while !self.stopped() {
            for s in &mut pcm {
                *s = mic(n);
                n += 1;
            }
            // Ca la un microfon real, cadrul e gata abia după ce a trecut.
            next += Duration::from_millis(20);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
            self.frame(&mut pcm);
        }
    }

    fn run_system(&mut self, name: Option<&str>) {
        while !self.stopped() {
            let reason = match self.session(name) {
                Ok(End::Stopped) => return,
                Ok(End::Switch) => {
                    tracing::info!("trec pe alt microfon");
                    continue;
                }
                Err(e) => e,
            };
            tracing::warn!("microfonul: {reason}");
            // Dacă vorbeam, fraza s-a întrerupt.
            if self.controls.transmitting() {
                (self.sink.speaking)(false);
            }
            self.transmitter.interrupt();
            self.controls.reset_meter();
            (self.sink.error)(Some(reason));
            let retry = Instant::now() + REOPEN_DELAY;
            while !self.stopped() && Instant::now() < retry {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    /// De la deschiderea microfonului până la oprire (`Ok`) sau defectare.
    fn session(&mut self, name: Option<&str>) -> Result<End, String> {
        let mic = open(name)?;
        let mut rx = mic.samples;
        let mut resampler = Resampler::new(mic.rate, VOICE_RATE)?;
        let mut raw: Vec<f32> = Vec::with_capacity(mic.rate as usize / 10);
        let mut pcm: Vec<f32> = Vec::with_capacity(VOICE_FRAME * 8);
        let mut first = true;
        let mut last_samples = Instant::now();
        let mut next_check = Instant::now() + DEVICE_CHECK;
        while !self.stopped() {
            if mic.failed.load(Relaxed) {
                return Err("microfonul s-a deconectat".into());
            }
            let now = Instant::now();
            if now >= next_check {
                next_check = now + DEVICE_CHECK;
                if should_switch(name, &mic.name) {
                    return Ok(End::Switch);
                }
            }
            let n = rx.slots();
            if n == 0 && now - last_samples > STALL {
                return Err("microfonul nu mai trimite sunet".into());
            }
            if n > 0 {
                last_samples = now;
                if first {
                    first = false;
                    (self.sink.error)(None);
                }
                raw.clear();
                if let Ok(chunk) = rx.read_chunk(n) {
                    let (a, b) = chunk.as_slices();
                    raw.extend_from_slice(a);
                    raw.extend_from_slice(b);
                    chunk.commit_all();
                }
                resampler.process(&raw, &mut pcm);
                let mut used = 0;
                while pcm.len() - used >= VOICE_FRAME {
                    // Copiem cadrul pe stivă ca să putem chema `self.frame`.
                    let mut frame = [0.0; VOICE_FRAME];
                    frame.copy_from_slice(&pcm[used..used + VOICE_FRAME]);
                    self.frame(&mut frame);
                    used += VOICE_FRAME;
                }
                pcm.drain(..used);
            }
            // Dormim cam cât mai lipsește până la cadrul următor: ~50 de
            // treziri pe secundă în loc de sute.
            let missing = (VOICE_FRAME - pcm.len()) as u64 * 1_000_000 / u64::from(VOICE_RATE);
            std::thread::sleep(Duration::from_micros(missing.clamp(2_000, 20_000)));
        }
        Ok(End::Stopped)
    }
}

/// De ce s-a terminat o sesiune de captură fără eroare.
enum End {
    Stopped,
    /// Trebuie deschis alt microfon (vezi `should_switch`).
    Switch,
}

/// Cât de des verificăm dacă s-a schimbat microfonul potrivit.
const DEVICE_CHECK: Duration = Duration::from_secs(2);
/// Fără niciun eșantion atâta timp (ex. după sleep), redeschidem microfonul.
const STALL: Duration = Duration::from_secs(5);

fn device_name(d: &cpal::Device) -> Option<String> {
    d.description().ok().map(|d| d.name().to_string())
}

/// Căști conectate sau scoase: trebuie alt microfon decât cel deschis?
/// - fără preferință, urmăm microfonul implicit al sistemului;
/// - cu preferință, dacă folosim altul pentru că lipsea, îl așteptăm să revină.
fn should_switch(wanted: Option<&str>, opened: &str) -> bool {
    match wanted {
        Some(w) if w == opened => false,
        Some(w) if input_devices().iter().any(|d| d == w) => true,
        _ => cpal::default_host()
            .default_input_device()
            .and_then(|d| device_name(&d))
            .is_some_and(|d| d != opened),
    }
}

/// Microfonul deschis. `_stream` trebuie doar ținut în viață.
struct Mic {
    _stream: cpal::Stream,
    samples: rtrb::Consumer<f32>,
    rate: u32,
    name: String,
    failed: Arc<AtomicBool>,
}

/// Eroarea, pe înțelesul utilizatorului.
fn explain(what: &str, e: &cpal::Error) -> String {
    match e.kind() {
        cpal::ErrorKind::PermissionDenied => permission::DENIED.into(),
        _ => format!("{what}: {e}"),
    }
}

fn open(name: Option<&str>) -> Result<Mic, String> {
    if permission::denied() {
        return Err(permission::DENIED.into());
    }
    let host = cpal::default_host();
    let named = name.and_then(|name| {
        host.input_devices()
            .ok()?
            .find(|d| d.description().is_ok_and(|desc| desc.name() == name))
    });
    let device = named
        .or_else(|| host.default_input_device())
        .ok_or("nu există niciun microfon")?;
    let supported = device
        .default_input_config()
        .map_err(|e| explain("configurația microfonului", &e))?;
    let config = supported.config();
    let rate = config.sample_rate;
    // 500 ms: loc destul și dacă firul nostru e amânat de sistem.
    let (tx, samples) = rtrb::RingBuffer::new(rate as usize / 2);
    let failed = Arc::new(AtomicBool::new(false));
    let f = Arc::clone(&failed);
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => build::<f32>(&device, config, tx, f),
        cpal::SampleFormat::I16 => build::<i16>(&device, config, tx, f),
        cpal::SampleFormat::I32 => build::<i32>(&device, config, tx, f),
        cpal::SampleFormat::U16 => build::<u16>(&device, config, tx, f),
        other => Err(format!("format de eșantion nesuportat: {other:?}")),
    }?;
    stream
        .play()
        .map_err(|e| explain("nu pot porni microfonul", &e))?;
    Ok(Mic {
        _stream: stream,
        samples,
        rate,
        name: device_name(&device).unwrap_or_default(),
        failed,
    })
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut tx: rtrb::Producer<f32>,
    failed: Arc<AtomicBool>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels.max(1) as usize;
    device
        .build_input_stream::<T, _, _>(
            config,
            // Timp real: fără alocări, fără lacăte. Media canalelor = mono.
            move |data, _| {
                for frame in data.chunks_exact(channels) {
                    let sum: f32 = frame.iter().map(|&s| f32::from_sample(s)).sum();
                    // Ring plin = firul nostru e blocat; pierdem eșantionul.
                    let _ = tx.push(sum / channels as f32);
                }
            },
            move |e| {
                tracing::warn!("eroare la microfon: {e}");
                // Restul (un buffer pierdut, altă rută audio) se rezolvă singure.
                if matches!(
                    e.kind(),
                    cpal::ErrorKind::DeviceNotAvailable
                        | cpal::ErrorKind::StreamInvalidated
                        | cpal::ErrorKind::PermissionDenied
                ) {
                    failed.store(true, Relaxed);
                }
            },
            None,
        )
        .map_err(|e| explain("nu pot deschide microfonul", &e))
}
