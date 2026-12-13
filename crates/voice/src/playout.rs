//! Redarea vocilor: câte un jitter buffer și un decodor per vorbitor, toate
//! adunate și trimise pe a doua intrare a mixerului din motorul audio.
//!
//! Firul e cadențat de placa de sunet: ținem în ring-ul mixerului 20–40 ms de
//! voce și adăugăm un cadru abia când scade sub 20 ms. Așa nu contează că
//! ceasul plăcii diferă de al nostru. Când nu vorbește nimeni, firul doarme
//! de tot, până la următorul pachet.

use crate::codec::VoiceDecoder;
use crate::jitter::{JitterBuffer, JitterStats, Playout};
use crate::process::soft_clip;
use crate::resample::Resampler;
use natrix_audio::{VoiceBus, VoiceSink};
use natrix_protocol::voice::{VOICE_FRAME, VOICE_RATE, VoicePacket};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// După ultimul cadru cu voce, atâta mai ținem muzica jos (ducking), ca să nu
/// urce și să coboare între cuvinte.
const DUCK_HOLD: Duration = Duration::from_millis(250);
/// Limita volumului per persoană (2 = de două ori mai tare).
pub const MAX_VOLUME: f32 = 2.0;
/// ID-urile de aici în sus sunt ale testului de microfon (serverul le dă pe
/// cele mici, în ordine). Testul se aude și când ești pe „deafen".
pub const TEST_SPEAKERS: u16 = 0xFF00;

/// Ce poate schimba utilizatorul la redare, oricând. (Firul de redare a vocii
/// nu e callback-ul audio, deci un mutex ținut o clipă e în regulă aici.)
#[derive(Default)]
pub struct PlayoutControls {
    /// „Deafen": nu auzim pe nimeni.
    deafened: AtomicBool,
    /// Volumul per vorbitor (după ID-ul din pachete); lipsă = 1.
    volumes: Mutex<HashMap<u16, f32>>,
}

impl PlayoutControls {
    pub fn set_deafened(&self, deafened: bool) {
        self.deafened.store(deafened, Ordering::Relaxed);
    }

    /// Înlocuiește toate volumele.
    pub fn set_volumes(&self, volumes: HashMap<u16, f32>) {
        *self.volumes.lock().unwrap() = volumes;
    }
}

/// Cât audio ținem minim în ring-ul mixerului (ms).
const MIN_QUEUED_MS: u32 = 20;
/// După atâta tăcere uităm vorbitorul (și eliberăm memoria decodorului).
const FORGET_AFTER: Duration = Duration::from_secs(30);
/// Cel mult atâția vorbitori simultan (releul oricum ne dă doar camera noastră).
const MAX_SPEAKERS: usize = 32;

/// Ce vede interfața / măsurătorile despre recepție.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PlayoutStats {
    /// Suma peste toți vorbitorii, de la intrarea în voce.
    pub jitter: JitterStats,
    /// Cea mai mare rezervă țintă curentă (ms); 0 = nimeni.
    pub buffer_ms: f64,
}

/// Un pachet sosit și momentul sosirii.
pub type Arrival = (bytes::Bytes, Instant);

/// Pornește firul de redare. Se oprește singur când toate capetele `Sender`
/// au fost distruse.
pub fn start(
    bus: VoiceBus,
    controls: Arc<PlayoutControls>,
    stats: Arc<Mutex<PlayoutStats>>,
) -> Result<Sender<Arrival>, String> {
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("natrix-voice-out".into())
        .spawn(move || Player::new(bus, controls, stats).run(&rx))
        .map_err(|e| format!("nu pot porni firul de redare a vocii: {e}"))?;
    Ok(tx)
}

struct Speaker {
    jitter: JitterBuffer,
    decoder: VoiceDecoder,
    last_packet: Instant,
    /// Volumul aplicat acum (trece lin la cel nou).
    volume: f32,
}

struct Player {
    bus: VoiceBus,
    controls: Arc<PlayoutControls>,
    /// Până când ținem muzica jos.
    duck_until: Instant,
    sink: Option<VoiceSink>,
    resampler: Option<Resampler>,
    speakers: HashMap<u16, Speaker>,
    origin: Instant,
    stats: Arc<Mutex<PlayoutStats>>,
    /// Cifrele vorbitorilor uitați, ca totalurile să nu scadă.
    past: JitterStats,
    /// Buffere refolosite.
    mix: [f32; VOICE_FRAME],
    out: Vec<f32>,
}

impl Player {
    fn new(bus: VoiceBus, controls: Arc<PlayoutControls>, stats: Arc<Mutex<PlayoutStats>>) -> Self {
        Self {
            bus,
            controls,
            duck_until: Instant::now(),
            sink: None,
            resampler: None,
            speakers: HashMap::new(),
            origin: Instant::now(),
            stats,
            past: JitterStats::default(),
            mix: [0.0; VOICE_FRAME],
            out: Vec::new(),
        }
    }

    fn run(&mut self, rx: &Receiver<Arrival>) {
        loop {
            let ducking = self.bus.mix().speaking();
            let idle = !ducking && self.speakers.values().all(|s| s.jitter.is_idle());
            let received = if idle {
                // Nimeni nu vorbește: dormim până la următorul pachet.
                rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                rx.recv_timeout(self.until_refill())
            };
            match received {
                Ok(arrival) => {
                    self.arrived(&arrival);
                    while let Ok(a) = rx.try_recv() {
                        self.arrived(&a);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            self.refill();
        }
        self.bus.mix().set_speaking(false);
        if let Some(sink) = self.sink.take() {
            self.bus.give_back(sink);
        }
    }

    fn arrived(&mut self, (data, at): &Arrival) {
        let Some(p) = VoicePacket::parse(data) else {
            return;
        };
        if !self.speakers.contains_key(&p.speaker) {
            let past = &mut self.past;
            self.speakers.retain(|_, s| {
                let keep = s.last_packet.elapsed() < FORGET_AFTER;
                if !keep {
                    past.add(s.jitter.stats());
                }
                keep
            });
            if self.speakers.len() >= MAX_SPEAKERS {
                return;
            }
            match VoiceDecoder::new() {
                Ok(decoder) => {
                    self.speakers.insert(
                        p.speaker,
                        Speaker {
                            jitter: JitterBuffer::default(),
                            decoder,
                            last_packet: *at,
                            volume: 1.0,
                        },
                    );
                }
                Err(e) => return tracing::warn!("{e}"),
            }
        }
        let now_ms = at.saturating_duration_since(self.origin).as_secs_f64() * 1_000.0;
        if let Some(s) = self.speakers.get_mut(&p.speaker) {
            s.last_packet = *at;
            s.jitter.push(p.seq, p.timestamp, p.payload, now_ms);
        }
    }

    /// Ne asigurăm că avem capătul curent al mixerului (placa se poate schimba).
    fn ensure_sink(&mut self) {
        if self.sink.as_ref().is_some_and(|s| !s.is_closed()) {
            return;
        }
        self.sink = self.bus.take().filter(|s| !s.is_closed());
        self.resampler = None;
        if let Some(sink) = &self.sink {
            match Resampler::new(VOICE_RATE, sink.rate()) {
                Ok(r) => self.resampler = Some(r),
                Err(e) => {
                    tracing::warn!("{e}");
                    self.sink = None;
                }
            }
        }
    }

    /// Cât mai avem până când ring-ul scade sub minim.
    fn until_refill(&self) -> Duration {
        let Some(sink) = &self.sink else {
            return Duration::from_millis(20);
        };
        let min = (sink.rate() * MIN_QUEUED_MS / 1_000) as usize;
        let extra = sink.queued().saturating_sub(min) as f64 / f64::from(sink.rate());
        Duration::from_secs_f64(extra.max(0.002))
    }

    fn refill(&mut self) {
        self.ensure_sink();
        // Fără placă de sunet nu redăm, dar golim bufferele în același ritm.
        let Some(rate) = self.sink.as_ref().map(VoiceSink::rate) else {
            self.mix_frame();
            return;
        };
        let min = (rate * MIN_QUEUED_MS / 1_000) as usize;
        // Cel mult câteva cadre pe tură, orice ar spune ring-ul.
        for _ in 0..4 {
            if self.sink.as_ref().is_none_or(|s| s.queued() >= min) {
                break;
            }
            self.mix_frame();
            self.out.clear();
            if let Some(r) = &mut self.resampler {
                r.process(&self.mix, &mut self.out);
            }
            if let Some(sink) = &mut self.sink {
                sink.push_mono(&self.out);
            }
        }
        self.report();
    }

    /// Decodează și adună câte 20 ms de la fiecare vorbitor.
    fn mix_frame(&mut self) {
        self.mix.fill(0.0);
        let now_ms = self.origin.elapsed().as_secs_f64() * 1_000.0;
        let mut pcm = [0.0f32; VOICE_FRAME];
        let deafened = self.controls.deafened.load(Ordering::Relaxed);
        let volumes = self.controls.volumes.lock().unwrap();
        for (&id, s) in &mut self.speakers {
            let target = if deafened && id < TEST_SPEAKERS {
                0.0
            } else {
                volumes.get(&id).map_or(1.0, |v| v.clamp(0.0, MAX_VOLUME))
            };
            match s.jitter.pop(now_ms) {
                Playout::Packet(p) => {
                    s.decoder.decode(&p, &mut pcm);
                    // Pe cine nu auzim nu are rost să dăm muzica mai încet.
                    if target > 0.0 {
                        self.duck_until = Instant::now() + DUCK_HOLD;
                    }
                }
                Playout::Fec(next) => s.decoder.decode_fec(&next, &mut pcm),
                Playout::Conceal | Playout::Gap => s.decoder.conceal(&mut pcm),
                Playout::Silence => continue,
            }
            let step = (target - s.volume) / VOICE_FRAME as f32;
            for (m, v) in self.mix.iter_mut().zip(&pcm) {
                s.volume += step;
                *m += v * s.volume;
            }
            s.volume = target;
        }
        drop(volumes);
        let speaking = Instant::now() < self.duck_until;
        self.bus.mix().set_speaking(speaking);
        for m in &mut self.mix {
            *m = soft_clip(*m);
        }
    }

    fn report(&self) {
        let mut total = PlayoutStats {
            jitter: self.past,
            buffer_ms: 0.0,
        };
        for s in self.speakers.values() {
            total.jitter.add(s.jitter.stats());
            total.buffer_ms = total.buffer_ms.max(s.jitter.target_ms());
        }
        *self.stats.lock().unwrap() = total;
    }
}
