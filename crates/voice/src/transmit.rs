//! Ce se întâmplă cu fiecare cadru de 20 ms de la microfon: decidem dacă se
//! transmite (push-to-talk sau activare vocală), îl codăm și facem pachetul.

use crate::codec::VoiceEncoder;
use crate::controls::{SILENCE_DB, VoiceControls, VoiceMode};
use crate::process::Agc;
use natrix_protocol::voice::{VOICE_FRAME, VOICE_HEADER, VOICE_MAX_PACKET};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Cât mai transmitem după ce nivelul scade sub prag (nu tăiem finalul
/// cuvintelor și nici pauzele scurte dintre ele): 300 ms.
const VAD_HANGOVER: u32 = 15;
/// După eliberarea tastei: 100 ms (lumea o ridică puțin prea devreme).
const PTT_RELEASE: u32 = 5;
/// Odată deschis, rămâne deschis până la pragul minus atât (fără „clipit").
const HYSTERESIS_DB: f32 = 6.0;

/// Nivelul RMS al unui cadru, în dB față de maxim.
pub fn level_db(pcm: &[f32]) -> f32 {
    let power = pcm.iter().map(|x| x * x).sum::<f32>() / pcm.len().max(1) as f32;
    (10.0 * (power + 1e-12).log10()).max(SILENCE_DB)
}

/// Poarta: se transmite sau nu?
#[derive(Default)]
struct Gate {
    open: bool,
    hold: u32,
}

impl Gate {
    fn update(&mut self, level: f32, c: &VoiceControls, testing: bool) -> bool {
        if c.muted() && !testing {
            // Mut înseamnă mut: imediat, fără coadă.
            *self = Self::default();
            return false;
        }
        let (active, hold) = match c.mode() {
            VoiceMode::Ptt => (c.ptt_pressed() || testing, PTT_RELEASE),
            VoiceMode::Vad => {
                let margin = if self.open { HYSTERESIS_DB } else { 0.0 };
                (level > c.threshold_db() - margin, VAD_HANGOVER)
            }
        };
        if active {
            self.open = true;
            self.hold = hold;
        } else if self.open {
            self.hold = self.hold.min(hold).saturating_sub(1);
            self.open = self.hold > 0;
        }
        self.open
    }
}

/// Unde a ajuns numerotarea pachetelor unei conexiuni. Supraviețuiește
/// schimbării microfonului și testului: dacă am lua-o de la zero, prietenii ar
/// crede că pachetele noi sunt vechi și nu ne-ar mai auzi o vreme.
#[derive(Debug, Clone, Copy)]
struct Numbering {
    /// Crește doar la pachetele trimise.
    seq: u16,
    /// Crește la fiecare cadru, și cât tăcem.
    timestamp: u32,
    /// Când am trecut prin ultimul cadru.
    at: Option<Instant>,
}

/// Numerotarea, împărțită de capturile succesive ale aceleiași conexiuni.
#[derive(Debug, Clone)]
pub struct PacketNumbers(Arc<Mutex<Numbering>>);

impl Default for PacketNumbers {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Numbering {
            seq: 0,
            timestamp: VOICE_FRAME as u32,
            at: None,
        })))
    }
}

/// O pauză mai lungă între cadre înseamnă că microfonul a lipsit.
const MIC_GAP: Duration = Duration::from_millis(200);

pub struct Transmitter {
    encoder: VoiceEncoder,
    gate: Gate,
    agc: Agc,
    was_open: bool,
    /// Testul de microfon: ignoră mutul și tasta PTT (nu se trimite nimic).
    testing: bool,
    /// Cadrul dinainte: îl trimitem și pe el când se deschide poarta, ca să
    /// nu se piardă prima consoană.
    previous: Vec<f32>,
    /// Copia locală a numerotării; o salvăm în `shared` după fiecare cadru.
    numbers: Numbering,
    shared: PacketNumbers,
    packet: [u8; VOICE_MAX_PACKET],
}

impl Transmitter {
    pub fn new(bitrate: i32, shared: PacketNumbers) -> Result<Self, String> {
        let numbers = *shared.0.lock().unwrap();
        Ok(Self {
            encoder: VoiceEncoder::new(bitrate)?,
            gate: Gate::default(),
            agc: Agc::default(),
            was_open: false,
            testing: false,
            previous: vec![0.0; VOICE_FRAME],
            numbers,
            shared,
            packet: [0; VOICE_MAX_PACKET],
        })
    }

    /// Pentru testul de microfon. E al transmițătorului, nu o comandă comună:
    /// altfel captura veche, care tocmai se oprește, ar putea trimite camerei
    /// un cadru deși ești pe mut.
    pub fn for_test(mut self) -> Self {
        self.testing = true;
        self
    }

    /// Procesează 20 ms de la microfon; `send` primește pachetele gata făcute.
    /// Întoarce `Some(true/false)` când începe / se termină o frază.
    pub fn frame(
        &mut self,
        pcm: &[f32],
        controls: &VoiceControls,
        send: &mut dyn FnMut(&[u8]),
    ) -> Option<bool> {
        // Cât a lipsit microfonul (schimbat, test), timpul a trecut totuși:
        // pentru cine ascultă trebuie să arate ca o pauză.
        let now = Instant::now();
        if let Some(gap) = self.numbers.at.map(|at| now - at)
            && gap > MIC_GAP
        {
            let frames = (gap.as_millis() / 20) as u32;
            self.numbers.timestamp = self
                .numbers
                .timestamp
                .wrapping_add(frames.wrapping_mul(VOICE_FRAME as u32));
        }
        self.numbers.at = Some(now);

        let level = level_db(pcm);
        controls.set_level_db(level);
        let open = self.gate.update(level, controls, self.testing);
        controls.set_transmitting(open);
        let changed = open != self.was_open;
        self.was_open = open;

        // Cât tăcem nu codăm nimic: CPU aproape zero.
        if open {
            if changed {
                self.encoder.reset();
                let mut previous = std::mem::take(&mut self.previous);
                let before = self.numbers.timestamp.wrapping_sub(VOICE_FRAME as u32);
                self.encode(&mut previous, before, controls, send);
                self.previous = previous;
            }
            let mut frame = [0.0; VOICE_FRAME];
            frame.copy_from_slice(pcm);
            self.encode(&mut frame, self.numbers.timestamp, controls, send);
        }
        self.previous.copy_from_slice(pcm);
        self.numbers.timestamp = self.numbers.timestamp.wrapping_add(VOICE_FRAME as u32);
        *self.shared.0.lock().unwrap() = self.numbers;
        changed.then_some(open)
    }

    /// Microfonul s-a întrerupt: fraza curentă s-a terminat.
    pub fn interrupt(&mut self) {
        self.gate = Gate::default();
        self.was_open = false;
    }

    fn encode(
        &mut self,
        pcm: &mut [f32],
        timestamp: u32,
        controls: &VoiceControls,
        send: &mut dyn FnMut(&[u8]),
    ) {
        self.agc.process(pcm, controls.agc());
        let Some(n) = self.encoder.encode(pcm, &mut self.packet[VOICE_HEADER..]) else {
            return; // DTX: liniște
        };
        // Vorbitorul (primii 2 octeți) îl scrie serverul.
        self.packet[2..4].copy_from_slice(&self.numbers.seq.to_be_bytes());
        self.packet[4..8].copy_from_slice(&timestamp.to_be_bytes());
        self.numbers.seq = self.numbers.seq.wrapping_add(1);
        send(&self.packet[..VOICE_HEADER + n]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::DEFAULT_BITRATE;
    use natrix_protocol::voice::VoicePacket;

    fn tone(n: usize, amp: f32) -> Vec<f32> {
        (0..VOICE_FRAME)
            .map(|i| {
                let t = (n * VOICE_FRAME + i) as f32 / 48_000.0;
                (t * 200.0 * std::f32::consts::TAU).sin() * amp
            })
            .collect()
    }

    /// (secvențe și timestamp-uri trimise, schimbările porții)
    fn run(
        t: &mut Transmitter,
        c: &VoiceControls,
        frames: impl Iterator<Item = Vec<f32>>,
    ) -> (Vec<(u16, u32)>, Vec<bool>) {
        let (mut sent, mut changes) = (vec![], vec![]);
        for pcm in frames {
            let change = t.frame(&pcm, c, &mut |p| {
                let p = VoicePacket::parse(p).unwrap();
                sent.push((p.seq, p.timestamp));
            });
            changes.extend(change);
        }
        (sent, changes)
    }

    #[test]
    fn nivelul_in_decibeli() {
        assert!((level_db(&tone(0, 1.0)) + 3.0).abs() < 0.2);
        assert!((level_db(&tone(0, 0.01)) + 43.0).abs() < 0.3);
        assert_eq!(level_db(&[0.0; VOICE_FRAME]), SILENCE_DB);
    }

    #[test]
    fn activarea_vocala_deschide_si_inchide_poarta() {
        let c = VoiceControls::default();
        let mut t = Transmitter::new(DEFAULT_BITRATE, PacketNumbers::default()).unwrap();
        let (sent, changes) = run(&mut t, &c, (0..10).map(|n| tone(n, 0.001)));
        assert!(sent.is_empty(), "sub prag nu se trimite nimic");
        assert!(changes.is_empty());

        let (sent, changes) = run(&mut t, &c, (0..10).map(|n| tone(n, 0.2)));
        assert_eq!(changes, [true]);
        assert_eq!(sent.len(), 11, "10 cadre + cel dinaintea deschiderii");
        assert!(
            sent.windows(2)
                .all(|w| w[1].0 == w[0].0 + 1 && w[1].1 == w[0].1 + 960)
        );

        let (_, changes) = run(&mut t, &c, (0..20).map(|n| tone(n, 0.0001)));
        assert_eq!(changes, [false], "se închide după ~300 ms de liniște");
    }

    #[test]
    fn dupa_pauza_secventa_continua_iar_timestampul_sare() {
        let c = VoiceControls::default();
        let mut t = Transmitter::new(DEFAULT_BITRATE, PacketNumbers::default()).unwrap();
        let (first, _) = run(&mut t, &c, (0..5).map(|n| tone(n, 0.2)));
        run(&mut t, &c, (0..100).map(|_| vec![0.0; VOICE_FRAME]));
        let (second, _) = run(&mut t, &c, (0..5).map(|n| tone(n, 0.2)));
        let gap = second[0].1 - first.last().unwrap().1;
        assert!(gap >= 99 * 960, "timestamp-ul arată cât a durat pauza");
        assert!(second[0].0 - first.last().unwrap().0 <= 20);
    }

    #[test]
    fn push_to_talk_ignora_nivelul() {
        let c = VoiceControls::default();
        c.set_mode(VoiceMode::Ptt);
        let mut t = Transmitter::new(DEFAULT_BITRATE, PacketNumbers::default()).unwrap();
        let (sent, _) = run(&mut t, &c, (0..10).map(|n| tone(n, 0.5)));
        assert!(sent.is_empty(), "fără tastă nu se trimite, oricât de tare");
        c.set_ptt_pressed(true);
        let (sent, changes) = run(&mut t, &c, (0..10).map(|n| tone(n, 0.01)));
        assert_eq!((sent.len(), changes), (11, vec![true]));
        c.set_ptt_pressed(false);
        let (sent, changes) = run(&mut t, &c, (0..10).map(|n| tone(n, 0.2)));
        assert_eq!(changes, [false]);
        assert_eq!(sent.len(), 4, "coadă scurtă după eliberare");
    }

    #[test]
    fn pe_mut_nu_iese_nimic() {
        for mode in [VoiceMode::Vad, VoiceMode::Ptt] {
            let c = VoiceControls::default();
            c.set_mode(mode);
            c.set_ptt_pressed(true);
            let mut t = Transmitter::new(DEFAULT_BITRATE, PacketNumbers::default()).unwrap();
            run(&mut t, &c, (0..5).map(|n| tone(n, 0.5)));
            c.set_muted(true);
            let (sent, changes) = run(&mut t, &c, (0..10).map(|n| tone(n, 0.5)));
            assert!(sent.is_empty(), "nici măcar coada");
            assert_eq!(changes, [false]);
        }
    }

    #[test]
    fn alta_captura_continua_numerotarea() {
        let c = VoiceControls::default();
        let numbers = PacketNumbers::default();
        let mut first = Transmitter::new(DEFAULT_BITRATE, numbers.clone()).unwrap();
        let (a, _) = run(&mut first, &c, (0..10).map(|n| tone(n, 0.2)));
        std::thread::sleep(Duration::from_millis(400));
        let mut second = Transmitter::new(DEFAULT_BITRATE, numbers).unwrap();
        let (b, _) = run(&mut second, &c, (0..10).map(|n| tone(n, 0.2)));
        let (last, next) = (a.last().unwrap(), b[0]);
        assert_eq!(next.0, last.0 + 1, "secvența continuă");
        assert!(next.1 - last.1 >= 19 * 960, "pauza se vede în timestamp");
    }
}
