//! Prelucrarea microfonului, pe cadre de 20 ms, în ordinea:
//!
//! ```text
//! microfon ─► trece-sus ─► anulare ecou ─► suprimare zgomot ─► poarta (PTT/VAD) ─► AGC ─► Opus
//! ```
//!
//! - **Trece-sus** (mereu pornit): taie sub 90 Hz (bubuituri, lovituri în birou,
//!   brum de la rețeaua electrică). Vocea începe mai sus.
//! - **Anularea ecoului** (oprită implicit): scade din microfon ce iese pe
//!   difuzoare. E utilă doar cu boxe; cu căști nu are ce anula.
//! - **Suprimarea zgomotului** (opțională): RNNoise, o rețea neuronală mică
//!   antrenată să separe vocea de ventilatoare, tastatură, stradă.
//! - **AGC**: aduce vocea la același nivel, oricât de departe e microfonul.
//!   E după poartă și învață doar cât vorbești, altfel ar amplifica zgomotul
//!   din pauze.

use crate::controls::VoiceControls;
use crate::resample::Resampler;
use crate::transmit::level_db;
use natrix_audio::{EchoReference, VoiceBus};
use natrix_protocol::voice::{VOICE_FRAME, VOICE_RATE};
use nnnoiseless::DenoiseState;
use sonora::config::{EchoCanceller as EchoConfig, MaxProcessingRate, Pipeline};
use sonora::{AudioProcessing, Config, StreamConfig};

/// Bibliotecile de prelucrare lucrează pe blocuri de 10 ms.
const BLOCK: usize = VOICE_FRAME / 2;

/// Toată prelucrarea dinaintea porții.
pub struct Processor {
    high_pass: HighPass,
    echo: Option<EchoCanceller>,
    denoise: Option<Box<DenoiseState<'static>>>,
    bus: VoiceBus,
}

impl Processor {
    pub fn new(bus: VoiceBus) -> Self {
        Self {
            high_pass: HighPass::new(90.0),
            echo: None,
            denoise: None,
            bus,
        }
    }

    /// Prelucrează 20 ms pe loc. Opțiunile se pot schimba oricând din setări.
    pub fn process(&mut self, pcm: &mut [f32; VOICE_FRAME], controls: &VoiceControls) {
        self.high_pass.process(pcm);

        if controls.echo_cancellation() != self.echo.is_some() {
            self.echo = controls
                .echo_cancellation()
                .then(|| EchoCanceller::new(self.bus.clone()));
        }
        if let Some(echo) = &mut self.echo {
            echo.process(pcm);
        }

        if controls.noise_suppression() != self.denoise.is_some() {
            self.denoise = controls.noise_suppression().then(DenoiseState::new);
        }
        if let Some(d) = &mut self.denoise {
            denoise(d, pcm);
        }
    }
}

/// RNNoise vrea valori la scara `i16`.
fn denoise(state: &mut DenoiseState<'static>, pcm: &mut [f32; VOICE_FRAME]) {
    let (mut input, mut output) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    for block in pcm.chunks_mut(BLOCK) {
        for (i, s) in input.iter_mut().zip(block.iter()) {
            *i = s * 32_768.0;
        }
        state.process_frame(&mut output, &input);
        for (s, o) in block.iter_mut().zip(&output) {
            *s = o / 32_768.0;
        }
    }
}

/// Filtru trece-sus Butterworth de ordinul 2 (12 dB/octavă).
struct HighPass {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}

impl HighPass {
    fn new(cutoff: f32) -> Self {
        let w = std::f32::consts::TAU * cutoff / VOICE_RATE as f32;
        let alpha = w.sin() / std::f32::consts::SQRT_2;
        let (cos, a0) = (w.cos(), 1.0 + alpha);
        let b0 = (1.0 + cos) / 2.0 / a0;
        Self {
            b: [b0, -2.0 * b0, b0],
            a: [-2.0 * cos / a0, (1.0 - alpha) / a0],
            z: [0.0; 2],
        }
    }

    fn process(&mut self, pcm: &mut [f32]) {
        for s in pcm {
            let x = *s;
            let y = self.b[0] * x + self.z[0];
            self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
            self.z[1] = self.b[2] * x - self.a[1] * y;
            *s = y;
        }
        // Valorile infinitezimale („denormale") ar încetini procesorul.
        for z in &mut self.z {
            if z.abs() < 1e-20 {
                *z = 0.0;
            }
        }
    }
}

/// Cât audio de referință poate rămâne nefolosit (ex. firul a fost amânat).
const MAX_REFERENCE: usize = VOICE_RATE as usize / 5;

/// Anularea ecoului: AEC3 din WebRTC, portat în Rust pur (`sonora`), deci
/// fără compilator C++ în plus.
///
/// Primește mixul complet (muzică + voci) exact cum l-a dat mixerul plăcii și
/// învață singur cu ce întârziere și cu ce formă se întoarce în microfon.
struct EchoCanceller {
    apm: AudioProcessing,
    bus: VoiceBus,
    reference: Option<EchoReference>,
    resampler: Option<Resampler>,
    raw: Vec<f32>,
    far: Vec<f32>,
}

impl EchoCanceller {
    fn new(bus: VoiceBus) -> Self {
        let stream = StreamConfig::new(VOICE_RATE, 1);
        let apm = AudioProcessing::builder()
            .config(Config {
                pipeline: Pipeline {
                    maximum_internal_processing_rate: MaxProcessingRate::Rate48kHz,
                    multi_channel_render: false,
                    multi_channel_capture: false,
                    ..Pipeline::default()
                },
                echo_canceller: Some(EchoConfig::default()),
                ..Config::default()
            })
            .capture_config(stream)
            .render_config(stream)
            .build();
        Self {
            apm,
            bus,
            reference: None,
            resampler: None,
            raw: Vec::new(),
            far: Vec::new(),
        }
    }

    /// Citește ce s-a redat de la ultimul cadru, la 48 kHz.
    fn read_reference(&mut self) {
        // La fiecare cadru: o captură veche, care tocmai se oprește, poate
        // anula cererea după ce am făcut-o noi.
        self.bus.mix().set_reference_wanted(true);
        if self.reference.as_ref().is_none_or(|r| r.is_closed()) {
            self.reference = self.bus.take_reference();
            self.far.clear();
            self.resampler = self
                .reference
                .as_ref()
                .and_then(|r| Resampler::new(r.rate(), VOICE_RATE).ok());
            if let Some(r) = &mut self.reference {
                // Ce era deja în ring e vechi.
                self.raw.clear();
                r.read(&mut self.raw);
            }
            return;
        }
        self.raw.clear();
        if let (Some(r), Some(resampler)) = (&mut self.reference, &mut self.resampler) {
            r.read(&mut self.raw);
            resampler.process(&self.raw, &mut self.far);
        }
        if self.far.len() > MAX_REFERENCE {
            let excess = self.far.len() - MAX_REFERENCE;
            self.far.drain(..excess);
        }
    }

    fn process(&mut self, pcm: &mut [f32; VOICE_FRAME]) {
        self.read_reference();
        self.feed_and_cancel(pcm);
    }

    fn feed_and_cancel(&mut self, pcm: &mut [f32; VOICE_FRAME]) {
        let mut out = [0.0f32; BLOCK];
        let blocks = self.far.len() / BLOCK;
        for block in self.far.as_chunks::<BLOCK>().0 {
            let _ = self.apm.process_render_f32(&[&block[..]], &mut [&mut out]);
        }
        self.far.drain(..blocks * BLOCK);
        for block in pcm.chunks_mut(BLOCK) {
            // Doar un punct de plecare: AEC3 își măsoară singur întârzierea.
            let _ = self.apm.set_stream_delay_ms(40);
            if self
                .apm
                .process_capture_f32(&[&*block], &mut [&mut out])
                .is_ok()
            {
                block.copy_from_slice(&out);
            }
        }
    }
}

/// Trece cadrele prin anularea ecoului, ca și cum ar ieși și pe difuzoare
/// (pentru măsurători: vezi `examples/cost.rs`).
pub fn measure_echo(frames: &[[f32; VOICE_FRAME]]) {
    let mut echo = EchoCanceller::new(VoiceBus::default());
    for f in frames {
        let mut mic = *f;
        echo.far.extend_from_slice(f);
        echo.feed_and_cancel(&mut mic);
    }
}

impl Drop for EchoCanceller {
    fn drop(&mut self) {
        self.bus.mix().set_reference_wanted(false);
        if let Some(r) = self.reference.take() {
            self.bus.give_back_reference(r);
        }
    }
}

/// Nivelul la care aducem vocea (dB RMS) și limitele amplificării.
const AGC_TARGET_DB: f32 = -20.0;
const AGC_MAX_DB: f32 = 20.0;
const AGC_MIN_DB: f32 = -12.0;
/// Pe cadru de 20 ms: urcă încet (6 dB/s), coboară repede (30 dB/s).
const AGC_UP_DB: f32 = 0.12;
const AGC_DOWN_DB: f32 = 0.6;
/// Sub atât e pauză între cuvinte: nu învățăm din ea.
const AGC_FLOOR_DB: f32 = -55.0;

/// Controlul automat al volumului microfonului.
pub struct Agc {
    /// Puterea medie a vocii (~0,5 s).
    power: f32,
    gain_db: f32,
    applied: f32,
}

impl Default for Agc {
    fn default() -> Self {
        Self {
            power: 0.0,
            gain_db: 0.0,
            applied: 1.0,
        }
    }
}

impl Agc {
    /// Prelucrează un cadru care se transmite.
    pub fn process(&mut self, pcm: &mut [f32], enabled: bool) {
        if enabled {
            let level = level_db(pcm);
            if level > AGC_FLOOR_DB {
                let power = 10f32.powf(level / 10.0);
                self.power = if self.power == 0.0 {
                    power
                } else {
                    self.power + (power - self.power) * 0.04
                };
                let wanted = AGC_TARGET_DB - 10.0 * self.power.log10();
                let wanted = wanted.clamp(AGC_MIN_DB, AGC_MAX_DB);
                self.gain_db += (wanted - self.gain_db).clamp(-AGC_DOWN_DB, AGC_UP_DB);
            }
        } else {
            self.gain_db = 0.0;
        }
        // Trecem lin de la amplificarea cadrului dinainte la cea nouă.
        let target = 10f32.powf(self.gain_db / 20.0);
        if target == 1.0 && self.applied == 1.0 {
            return;
        }
        let step = (target - self.applied) / pcm.len() as f32;
        for s in pcm {
            self.applied += step;
            *s = soft_clip(*s * self.applied);
        }
        self.applied = target;
    }

    pub fn gain_db(&self) -> f32 {
        self.gain_db
    }
}

/// Peste 0,7 comprimăm lin, ca vârfurile (sau mai mulți vorbitori adunați) să
/// nu pârâie.
pub fn soft_clip(x: f32) -> f32 {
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
    use crate::capture::fake_speech;

    fn tone(freq: f32, amp: f32, n: usize) -> [f32; VOICE_FRAME] {
        std::array::from_fn(|i| {
            let t = (n * VOICE_FRAME + i) as f32 / VOICE_RATE as f32;
            (t * freq * std::f32::consts::TAU).sin() * amp
        })
    }

    /// Zgomot alb determinist.
    struct Noise(u32);
    impl Noise {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
        }
    }

    #[test]
    fn trece_sus_taie_bubuitul_si_pastreaza_vocea() {
        let gain = |freq: f32| {
            let mut f = HighPass::new(90.0);
            let mut last = 0.0;
            for n in 0..20 {
                let mut pcm = tone(freq, 0.5, n);
                f.process(&mut pcm);
                last = level_db(&pcm);
            }
            last - level_db(&tone(freq, 0.5, 19))
        };
        assert!(gain(25.0) < -20.0, "{}", gain(25.0));
        assert!(gain(50.0) < -9.0, "{}", gain(50.0));
        assert!(gain(250.0) > -0.5, "{}", gain(250.0));
    }

    #[test]
    fn agc_aduce_vocea_slaba_si_pe_cea_tare_la_acelasi_nivel() {
        let settle = |amp: f32| {
            let mut agc = Agc::default();
            let mut level = 0.0;
            for n in 0..300 {
                let mut pcm = tone(200.0, amp, n);
                agc.process(&mut pcm, true);
                assert!(pcm.iter().all(|s| s.abs() <= 1.0));
                level = level_db(&pcm);
            }
            level
        };
        assert!((settle(0.03) - AGC_TARGET_DB).abs() < 1.0);
        assert!((settle(0.4) - AGC_TARGET_DB).abs() < 1.5);
        // Amplificarea are o limită: șoapta nu devine strigăt.
        assert!(settle(0.004) < AGC_TARGET_DB - 5.0);
    }

    #[test]
    fn agc_nu_invata_din_liniste() {
        let mut agc = Agc::default();
        for n in 0..500 {
            agc.process(&mut tone(200.0, 0.001, n), true);
        }
        assert_eq!(agc.gain_db(), 0.0);
    }

    #[test]
    fn suprimarea_scade_zgomotul() {
        let controls = VoiceControls::default();
        controls.set_noise_suppression(true);
        let mut p = Processor::new(VoiceBus::default());
        let mut noise = Noise(0x1234_5678);
        let (mut before, mut after) = (0.0, 0.0);
        // Zgomot „maro" (ventilator, trafic). Pe cel perfect alb, care nu prea
        // există într-o cameră, RNNoise abia reacționează.
        let mut brown = 0.0;
        for _ in 0..150 {
            let mut pcm: [f32; VOICE_FRAME] = std::array::from_fn(|_| {
                brown = 0.998 * brown + noise.next() * 0.02;
                brown * 0.3
            });
            before = level_db(&pcm);
            p.process(&mut pcm, &controls);
            after = level_db(&pcm);
        }
        eprintln!("zgomot: {before:.0} dB → {after:.0} dB");
        assert!(after < before - 15.0, "{before:.1} → {after:.1}");
    }

    /// Ecoul simulat: difuzorul se aude în microfon mai încet, după 60 ms.
    #[test]
    fn anularea_scade_ecoul() {
        let mut echo = EchoCanceller::new(VoiceBus::default());
        let speech = fake_speech();
        let mut noise = Noise(0x0BAD_CAFE);
        let delay = 2_880;
        let mut played: Vec<f32> = vec![0.0; delay];
        let (mut raw, mut left) = (0.0f64, 0.0f64);
        for n in 0..700usize {
            // „Muzică": voce sintetică + zgomot larg, ca să aibă tot spectrul.
            let far: Vec<f32> = (0..VOICE_FRAME)
                .map(|i| speech((n * VOICE_FRAME + i) as u64) + noise.next() * 0.1)
                .collect();
            played.extend(&far);
            echo.far.extend(&far);
            let start = n * VOICE_FRAME;
            let mut mic: [f32; VOICE_FRAME] = std::array::from_fn(|i| played[start + i] * 0.4);
            let energy = |x: &[f32]| x.iter().map(|s| f64::from(s * s)).sum::<f64>();
            let before = energy(&mic);
            echo.feed_and_cancel(&mut mic);
            if n > 300 {
                raw += before;
                left += energy(&mic);
            }
        }
        let reduction = 10.0 * (raw / left.max(1e-12)).log10();
        eprintln!("ecou redus cu {reduction:.0} dB");
        assert!(reduction > 20.0, "{reduction:.1} dB");
    }

    #[test]
    fn soft_clip_nu_depaseste_si_nu_schimba_nivelul_normal() {
        assert_eq!(soft_clip(0.5), 0.5);
        assert!(soft_clip(3.0) <= 1.0 && soft_clip(-3.0) >= -1.0);
        assert!(soft_clip(0.9) > soft_clip(0.8));
    }
}
