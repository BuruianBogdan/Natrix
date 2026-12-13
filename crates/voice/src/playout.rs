//! Redarea vocilor: câte un jitter buffer și un decodor per vorbitor, toate
//! adunate și trimise pe a doua intrare a mixerului din motorul audio.
//!
//! Firul e cadențat de placa de sunet: ținem în ring-ul mixerului 20–40 ms de
//! voce și adăugăm un cadru abia când scade sub 20 ms. Așa nu contează că
//! ceasul plăcii diferă de al nostru. Când nu vorbește nimeni, firul doarme
//! de tot, până la următorul pachet.

use crate::codec::VoiceDecoder;
use crate::jitter::{JitterBuffer, JitterStats, Playout};
use crate::resample::Resampler;
use natrix_audio::{VoiceBus, VoiceSink};
use natrix_protocol::voice::{VOICE_FRAME, VOICE_RATE, VoicePacket};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
pub fn start(bus: VoiceBus, stats: Arc<Mutex<PlayoutStats>>) -> Result<Sender<Arrival>, String> {
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("natrix-voice-out".into())
        .spawn(move || Player::new(bus, stats).run(&rx))
        .map_err(|e| format!("nu pot porni firul de redare a vocii: {e}"))?;
    Ok(tx)
}

struct Speaker {
    jitter: JitterBuffer,
    decoder: VoiceDecoder,
    last_packet: Instant,
}

struct Player {
    bus: VoiceBus,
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
    fn new(bus: VoiceBus, stats: Arc<Mutex<PlayoutStats>>) -> Self {
        Self {
            bus,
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
            let idle = self.speakers.values().all(|s| s.jitter.is_idle());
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
        for s in self.speakers.values_mut() {
            match s.jitter.pop(now_ms) {
                Playout::Packet(p) => s.decoder.decode(&p, &mut pcm),
                Playout::Fec(next) => s.decoder.decode_fec(&next, &mut pcm),
                Playout::Conceal | Playout::Gap => s.decoder.conceal(&mut pcm),
                Playout::Silence => continue,
            }
            for (m, v) in self.mix.iter_mut().zip(&pcm) {
                *m += v;
            }
        }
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

/// Când vorbesc mai mulți deodată suma poate depăși 1,0: peste 0,7 o comprimăm
/// lin, ca să nu pârâie.
fn soft_clip(x: f32) -> f32 {
    const KNEE: f32 = 0.7;
    let a = x.abs();
    if a <= KNEE {
        return x;
    }
    let over = (a - KNEE) / (1.0 - KNEE);
    (KNEE + (1.0 - KNEE) * over.tanh()).copysign(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soft_clip_nu_depaseste_si_nu_schimba_nivelul_normal() {
        assert_eq!(soft_clip(0.5), 0.5);
        assert!(soft_clip(3.0) <= 1.0 && soft_clip(-3.0) >= -1.0);
        assert!(soft_clip(0.9) > soft_clip(0.8));
    }
}
