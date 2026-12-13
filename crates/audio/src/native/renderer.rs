//! Partea care rulează în CALLBACK-UL AUDIO: placa de sunet ne cere „dă-mi
//! următoarele N eșantioane" de sute de ori pe secundă, iar noi trebuie să
//! răspundem în câteva sute de microsecunde, de fiecare dată.
//!
//! # De ce callback-ul nu alocă și nu blochează niciodată
//!
//! Callback-ul rulează pe un fir de prioritate maximă al sistemului, cu un
//! termen fix: dacă întârzie, placa rămâne fără date și se aude un „clic"
//! sau o întrerupere (underrun). Orice operație cu durată imprevizibilă e
//! deci interzisă aici:
//!
//! - **alocarea de memorie** (`Vec::push`, `Box::new`, `format!`…): alocatorul
//!   poate lua un lock intern sau poate cere memorie de la sistem — uneori
//!   durează microsecunde, alteori milisecunde;
//! - **mutex-uri**: dacă alt fir ține lacătul (și poate a fost suspendat de
//!   sistem chiar atunci), callback-ul așteaptă după el („inversiune de
//!   prioritate");
//! - **I/O, log-uri, decodare**: durată imprevizibilă.
//!
//! De aceea totul vine pregătit: firul de decodare pune eșantioanele într-un
//! ring buffer lock-free (`rtrb`), iar aici doar le copiem. Comunicarea cu
//! restul aplicației se face prin numere atomice (`Shared`). Buffer-ele sunt
//! alocate o singură dată, la pornire.
//!
//! Ce face callback-ul, pe fiecare cadru stereo:
//! 1. ia un cadru din ring-ul de muzică (sau îl aruncă, după un seek);
//! 2. aplică volumul, cu RAMPĂ (fără pocnituri la pauză/play/seek), și
//!    ducking-ul (muzica scade lin cât vorbește cineva);
//! 3. adună a doua intrare a mixerului (`aux`: clicurile de calibrare; în
//!    Faza 5, vocea); fiecare are ring-ul ei, pentru că vin de pe fire diferite;
//! 4. copiază mixul final în ring-ul de referință, dacă anularea ecoului îl cere;
//! 5. numără cadrele redate: contorul e sursa de adevăr pentru poziție.

use super::voice_bus::VoiceMix;
use rtrb::{Consumer, Producer};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

/// Durata rampelor de volum (pauză, play, seek, schimbarea volumului).
pub const RAMP: Duration = Duration::from_millis(5);

/// Ducking: constantele de timp ale curbei (exponențială, deci fără colțuri
/// care s-ar auzi). Coboară repede, ca să nu acopere primul cuvânt, și revine
/// încet, ca să nu „pompeze" între cuvinte.
const DUCK_ATTACK: Duration = Duration::from_millis(60);
const DUCK_RELEASE: Duration = Duration::from_millis(350);

/// Starea împărțită între callback, firul de decodare și motor. Doar atomice.
#[derive(Debug)]
pub struct Shared {
    /// Rata plăcii de sunet (Hz).
    pub device_rate: u32,
    /// Câte cadre de muzică a dat callback-ul plăcii (contorul de poziție).
    pub consumed: AtomicU64,
    /// Câte cadre a pus firul de decodare în ring (același „ceas" de cadre).
    pub produced: AtomicU64,
    /// Cadrele cu indexul sub această valoare sunt vechi (dinainte de un
    /// seek / o piesă nouă) și trebuie aruncate, nu redate.
    pub flush_to: AtomicU64,
    pub paused: AtomicBool,
    /// Volumul țintă, ca biți de `f32`.
    volume_bits: AtomicU32,
    /// Latența ieșirii măsurată de cpal (ns): cât durează de la callback
    /// până se aude eșantionul.
    pub latency_ns: AtomicU64,
    /// Câte cadre au lipsit (ring gol = decodarea n-a ținut pasul).
    pub underruns: AtomicU64,
    /// `true` cât timp firul de decodare are o piesă de decodat. Un ring gol
    /// după ce piesa s-a terminat nu e un „underrun", e doar finalul.
    pub feeding: AtomicBool,
    /// De câte ori a fost chemat callback-ul: dacă stă pe loc, placa a murit.
    pub callbacks: AtomicU64,
    /// Placa a anunțat că nu mai merge (ex. căști scoase).
    pub lost: AtomicBool,
}

impl Shared {
    pub fn new(device_rate: u32) -> Self {
        Self {
            device_rate,
            consumed: AtomicU64::new(0),
            produced: AtomicU64::new(0),
            flush_to: AtomicU64::new(0),
            paused: AtomicBool::new(true),
            volume_bits: AtomicU32::new(1.0f32.to_bits()),
            latency_ns: AtomicU64::new(0),
            underruns: AtomicU64::new(0),
            feeding: AtomicBool::new(false),
            callbacks: AtomicU64::new(0),
            lost: AtomicBool::new(false),
        }
    }

    pub fn set_volume(&self, v: f32) {
        self.volume_bits
            .store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed))
    }

    pub fn latency(&self) -> Duration {
        Duration::from_nanos(self.latency_ns.load(Ordering::Relaxed))
    }
}

/// Starea callback-ului. Totul e alocat la creare.
pub struct Renderer {
    music: Consumer<f32>,
    aux: Consumer<f32>,
    /// Tot pe a doua intrare a mixerului: vocile celorlalți, deja mixate.
    /// Ring separat de `aux` fiindcă îl scrie alt fir (un ring lock-free are
    /// un singur producător).
    voice: Consumer<f32>,
    /// Mixul final (mono), pentru anularea ecoului.
    reference: Producer<f32>,
    mix: Arc<VoiceMix>,
    shared: Arc<Shared>,
    /// Volumul aplicat acum (urcă/coboară spre țintă cu `step` pe cadru).
    gain: f32,
    step: f32,
    /// Factorul de ducking aplicat acum și cât se apropie de țintă pe cadru.
    duck: f32,
    duck_attack: f32,
    duck_release: f32,
}

impl Renderer {
    pub fn new(
        music: Consumer<f32>,
        aux: Consumer<f32>,
        voice: Consumer<f32>,
        reference: Producer<f32>,
        mix: Arc<VoiceMix>,
        shared: Arc<Shared>,
    ) -> Self {
        let ramp_frames = (RAMP.as_secs_f64() * shared.device_rate as f64).max(1.0);
        let rate = shared.device_rate as f32;
        let coefficient = |t: Duration| 1.0 - (-1.0 / (t.as_secs_f32() * rate)).exp();
        Self {
            music,
            aux,
            voice,
            reference,
            mix,
            duck: 1.0,
            duck_attack: coefficient(DUCK_ATTACK),
            duck_release: coefficient(DUCK_RELEASE),
            shared,
            gain: 0.0,
            step: (1.0 / ramp_frames) as f32,
        }
    }

    /// Umple `out` (intercalat, `channels` canale). Apelat din callback-ul
    /// plăcii de sunet. Fără alocări, fără lock-uri, fără așteptări.
    pub fn render(&mut self, out: &mut [f32], channels: usize) {
        let channels = channels.max(1);
        let (paused, volume, flush_to, mut consumed, feeding) = {
            let s = &*self.shared;
            (
                s.paused.load(Ordering::Relaxed),
                s.volume(),
                s.flush_to.load(Ordering::Acquire),
                s.consumed.load(Ordering::Relaxed),
                s.feeding.load(Ordering::Relaxed),
            )
        };
        self.shared.callbacks.fetch_add(1, Ordering::Relaxed);
        let mut underruns = 0u64;
        let duck_target = self.mix.music_gain();
        let duck_step = if duck_target < self.duck {
            self.duck_attack
        } else {
            self.duck_release
        };
        let tap = self.mix.reference_wanted();

        for frame in out.chunks_mut(channels) {
            self.duck += (duck_target - self.duck) * duck_step;
            let flushing = consumed < flush_to;
            let silent = paused || flushing;

            // Liniște completă: în pauză nu consumăm nimic; după un seek
            // aruncăm cadrele vechi (abia după ce volumul a coborât la 0, ca
            // tăietura să nu se audă).
            if silent && self.gain <= 0.0 {
                self.gain = 0.0;
                if flushing {
                    let stale = (flush_to - consumed) as usize;
                    let available = self.music.slots() / 2;
                    let n = stale.min(available);
                    if n > 0
                        && let Ok(chunk) = self.music.read_chunk(n * 2)
                    {
                        chunk.commit_all();
                        consumed += n as u64;
                    }
                }
                let (l, r) = self.next_aux();
                self.output(frame, l, r, tap);
                continue;
            }

            // Un cadru de muzică. Dacă ring-ul e gol (decodarea n-a ținut
            // pasul, sau abia pornim), dăm liniște și coborâm volumul la 0:
            // când revin datele, intră cu rampă, nu cu o pocnitură.
            if self.music.slots() < 2 {
                if feeding && !flushing && !paused {
                    underruns += 1;
                }
                self.gain = 0.0;
                let (al, ar) = self.next_aux();
                self.output(frame, al, ar, tap);
                continue;
            }
            let l = self.music.pop().unwrap_or(0.0);
            let r = self.music.pop().unwrap_or(0.0);
            consumed += 1;

            // Rampa de volum: spre 0 dacă trebuie să tăcem, altfel spre volum.
            let target = if silent { 0.0 } else { volume };
            if self.gain < target {
                self.gain = (self.gain + self.step).min(target);
            } else if self.gain > target {
                self.gain = (self.gain - self.step).max(target);
            }

            let (al, ar) = self.next_aux();
            let g = self.gain * self.duck;
            self.output(frame, l * g + al, r * g + ar, tap);
        }

        self.shared.consumed.store(consumed, Ordering::Release);
        if underruns > 0 {
            self.shared
                .underruns
                .fetch_add(underruns, Ordering::Relaxed);
        }
    }

    /// Scrie cadrul final și, la cerere, îl copiază ca referință de ecou.
    /// Ring plin (nu citește nimeni) = eșantionul se pierde, fără așteptare.
    #[inline]
    fn output(&mut self, frame: &mut [f32], l: f32, r: f32, tap: bool) {
        write_frame(frame, l, r);
        if tap {
            let _ = self.reference.push((l + r) * 0.5);
        }
    }

    /// A doua intrare a mixerului (fără volum de muzică, fără pauză):
    /// clicurile de calibrare + vocile.
    #[inline]
    fn next_aux(&mut self) -> (f32, f32) {
        let (al, ar) = pop_frame(&mut self.aux);
        let (vl, vr) = pop_frame(&mut self.voice);
        (al + vl, ar + vr)
    }
}

/// Un cadru stereo din ring, sau liniște dacă e gol.
#[inline]
fn pop_frame(ring: &mut Consumer<f32>) -> (f32, f32) {
    if ring.slots() >= 2 {
        (ring.pop().unwrap_or(0.0), ring.pop().unwrap_or(0.0))
    } else {
        (0.0, 0.0)
    }
}

/// Scrie un cadru stereo pe oricâte canale are placa.
#[inline]
fn write_frame(frame: &mut [f32], l: f32, r: f32) {
    match frame.len() {
        1 => frame[0] = (l + r) * 0.5,
        _ => {
            frame[0] = l;
            frame[1] = r;
            for x in &mut frame[2..] {
                *x = 0.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtrb::RingBuffer;

    const RATE: u32 = 48_000;

    struct Rig {
        music: rtrb::Producer<f32>,
        aux: rtrb::Producer<f32>,
        voice: rtrb::Producer<f32>,
        reference: rtrb::Consumer<f32>,
        mix: Arc<VoiceMix>,
        shared: Arc<Shared>,
        r: Renderer,
    }

    fn rig() -> Rig {
        let (music, mc) = RingBuffer::new(48_000 * 2);
        let (aux, ac) = RingBuffer::new(4_800 * 2);
        let shared = Arc::new(Shared::new(RATE));
        let (voice, vc) = RingBuffer::new(4_800 * 2);
        let (tap, reference) = RingBuffer::new(48_000);
        let mix = Arc::new(VoiceMix::default());
        let r = Renderer::new(mc, ac, vc, tap, mix.clone(), shared.clone());
        Rig {
            music,
            aux,
            voice,
            reference,
            mix,
            shared,
            r,
        }
    }

    /// Pune `n` cadre constante (valoarea `v` pe ambele canale).
    fn feed(rig: &mut Rig, n: usize, v: f32) {
        for _ in 0..n {
            rig.music.push(v).unwrap();
            rig.music.push(v).unwrap();
        }
        rig.shared.produced.fetch_add(n as u64, Ordering::Relaxed);
    }

    fn render(rig: &mut Rig, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0; frames * 2];
        rig.r.render(&mut out, 2);
        out
    }

    fn consumed(rig: &Rig) -> u64 {
        rig.shared.consumed.load(Ordering::Relaxed)
    }

    #[test]
    fn in_pauza_nu_consuma_si_tace() {
        let mut rig = rig();
        feed(&mut rig, 1_000, 0.5);
        let out = render(&mut rig, 480);
        assert!(out.iter().all(|x| *x == 0.0));
        assert_eq!(consumed(&rig), 0);
    }

    #[test]
    fn play_porneste_cu_rampa_fara_pocnitura() {
        let mut rig = rig();
        feed(&mut rig, 2_000, 1.0);
        rig.shared.paused.store(false, Ordering::Relaxed);
        let out = render(&mut rig, 1_000);
        // Rampa de 5 ms = 240 cadre la 48 kHz: pornește de aproape 0...
        assert!(out[0] < 0.01, "{}", out[0]);
        // ...urcă monoton, fără salturi mari...
        let left: Vec<f32> = out.iter().step_by(2).copied().collect();
        for w in left.windows(2) {
            assert!(w[1] >= w[0] && w[1] - w[0] < 0.01);
        }
        // ...și ajunge la volum după rampă.
        assert!((left[300] - 1.0).abs() < 1e-6);
        assert_eq!(consumed(&rig), 1_000);
    }

    #[test]
    fn pauza_coboara_lin_apoi_se_opreste_din_consumat() {
        let mut rig = rig();
        feed(&mut rig, 5_000, 1.0);
        rig.shared.paused.store(false, Ordering::Relaxed);
        render(&mut rig, 1_000);
        rig.shared.paused.store(true, Ordering::Relaxed);
        let out = render(&mut rig, 1_000);
        let left: Vec<f32> = out.iter().step_by(2).copied().collect();
        assert!(left[0] > 0.99, "pornește de la volum plin");
        for w in left.windows(2) {
            assert!(w[1] <= w[0] && w[0] - w[1] < 0.01, "coboară lin");
        }
        assert_eq!(left[999], 0.0);
        // A consumat doar cât a durat rampa (~240 cadre), apoi s-a oprit.
        let c = consumed(&rig);
        assert!((1_235..=1_245).contains(&c), "{c}");
        render(&mut rig, 1_000);
        assert_eq!(consumed(&rig), c, "în pauză poziția stă pe loc");
    }

    #[test]
    fn dupa_seek_cadrele_vechi_sunt_aruncate_cu_rampa() {
        let mut rig = rig();
        feed(&mut rig, 3_000, 1.0); // muzica „veche"
        rig.shared.paused.store(false, Ordering::Relaxed);
        render(&mut rig, 500);
        // Seek: firul de decodare marchează tot ce a produs până acum drept vechi
        // și pune cadrele noi (valoarea 0.25).
        let produced = rig.shared.produced.load(Ordering::Relaxed);
        rig.shared.flush_to.store(produced, Ordering::Release);
        feed(&mut rig, 3_000, 0.25);

        let out = render(&mut rig, 2_000);
        let left: Vec<f32> = out.iter().step_by(2).copied().collect();
        // Rampă în jos pe muzica veche, apoi pe noua muzică rampă în sus.
        assert!(left[0] > 0.99);
        let min_at = left
            .iter()
            .position(|x| *x == 0.0)
            .expect("tăietura e la volum 0");
        assert!(min_at < 300);
        assert!(
            (left[1_999] - 0.25).abs() < 1e-6,
            "acum se aude muzica nouă"
        );
        // Nicio valoare „veche" (1.0) după tăietură.
        assert!(left[min_at..].iter().all(|x| *x <= 0.25 + 1e-6));
        assert!(consumed(&rig) >= produced, "cadrele vechi au fost sărite");
    }

    #[test]
    fn mixerul_aduna_a_doua_intrare_chiar_si_in_pauza() {
        let mut rig = rig();
        feed(&mut rig, 1_000, 0.5);
        for _ in 0..10 {
            rig.aux.push(0.1).unwrap();
            rig.aux.push(-0.1).unwrap();
        }
        // Muzica în pauză, dar clicul de calibrare (aux) se aude.
        let out = render(&mut rig, 20);
        assert!((out[0] - 0.1).abs() < 1e-6 && (out[1] + 0.1).abs() < 1e-6);
        assert_eq!(out[20], 0.0, "după aux: liniște");

        // În redare: muzica (cu volum) + aux.
        rig.shared.paused.store(false, Ordering::Relaxed);
        render(&mut rig, 300); // trecem de rampă
        rig.aux.push(0.2).unwrap();
        rig.aux.push(0.2).unwrap();
        rig.shared.set_volume(0.5);
        let out = render(&mut rig, 600);
        assert!((out[0] - (0.5 * 0.99 + 0.2)).abs() < 0.02, "{}", out[0]);
        assert!((out[1198] - 0.25).abs() < 1e-6, "volum 0.5 × muzică 0.5");
    }

    #[test]
    fn vocea_se_aduna_peste_muzica_si_se_aude_si_in_pauza() {
        let mut rig = rig();
        feed(&mut rig, 2_000, 0.5);
        for _ in 0..10 {
            rig.voice.push(0.2).unwrap();
            rig.voice.push(0.2).unwrap();
        }
        let out = render(&mut rig, 20);
        assert!((out[0] - 0.2).abs() < 1e-6, "vocea se aude și fără muzică");
        assert_eq!(out[20], 0.0);

        rig.shared.paused.store(false, Ordering::Relaxed);
        render(&mut rig, 300);
        for _ in 0..4 {
            rig.voice.push(0.2).unwrap();
            rig.aux.push(0.1).unwrap();
        }
        let out = render(&mut rig, 10);
        assert!(
            (out[0] - 0.8).abs() < 1e-6,
            "muzică + voce + clic: {}",
            out[0]
        );
        assert!((out[10] - 0.5).abs() < 1e-6, "apoi doar muzica");
    }

    #[test]
    fn ducking_coboara_lin_muzica_si_o_readuce() {
        let mut rig = rig();
        feed(&mut rig, 48_000, 0.5);
        rig.mix.set_duck_db(12.0);
        rig.shared.paused.store(false, Ordering::Relaxed);
        render(&mut rig, 4_800);
        let mut all = vec![];
        rig.mix.set_speaking(true);
        all.extend(render(&mut rig, 14_400)); // 300 ms
        let ducked = *all.last().unwrap();
        // −12 dB = de 4 ori mai încet.
        assert!((ducked - 0.5 * 0.2512).abs() < 0.005, "{ducked}");
        let after_60ms = all[2 * 2_880];
        assert!(after_60ms < 0.30, "coboară repede: {after_60ms}");
        rig.mix.set_speaking(false);
        let back = render(&mut rig, 28_000);
        assert!(back[2 * 2_880] < 0.25, "revine încet");
        assert!(*back.last().unwrap() > 0.4, "dar revine");
        all.extend(back);
        // Fără pocnituri: pasul dintre două cadre rămâne minuscul.
        let jump = all
            .iter()
            .step_by(2)
            .zip(all.iter().step_by(2).skip(1))
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(jump < 0.001, "salt de {jump}");
    }

    #[test]
    fn ducking_nu_atinge_vocea() {
        let mut rig = rig();
        rig.mix.set_speaking(true);
        render(&mut rig, 48_000);
        rig.voice.push(0.3).unwrap();
        rig.voice.push(0.3).unwrap();
        assert!((render(&mut rig, 1)[0] - 0.3).abs() < 1e-6);
    }

    #[test]
    fn referinta_de_ecou_e_mixul_complet_si_doar_la_cerere() {
        let mut rig = rig();
        render(&mut rig, 100);
        assert_eq!(rig.reference.slots(), 0);
        rig.mix.set_reference_wanted(true);
        feed(&mut rig, 2_000, 0.5);
        rig.shared.paused.store(false, Ordering::Relaxed);
        render(&mut rig, 480);
        rig.voice.push(0.2).unwrap();
        rig.voice.push(0.2).unwrap();
        render(&mut rig, 1);
        let all: Vec<f32> = std::iter::from_fn(|| rig.reference.pop().ok()).collect();
        assert_eq!(all.len(), 481);
        assert!((all[480] - 0.7).abs() < 1e-6, "muzică + voce");
    }

    #[test]
    fn ring_gol_inseamna_liniste_si_underrun_nu_avans() {
        let mut rig = rig();
        feed(&mut rig, 100, 0.5);
        rig.shared.feeding.store(true, Ordering::Relaxed);
        rig.shared.paused.store(false, Ordering::Relaxed);
        render(&mut rig, 300);
        assert_eq!(consumed(&rig), 100, "poziția nu inventează cadre");
        assert_eq!(rig.shared.underruns.load(Ordering::Relaxed), 200);
    }

    #[test]
    fn placa_mono_si_placa_cu_multe_canale() {
        let mut rig = rig();
        for _ in 0..1_000 {
            rig.music.push(0.4).unwrap();
            rig.music.push(0.2).unwrap();
        }
        rig.shared.paused.store(false, Ordering::Relaxed);
        let mut mono = vec![0.0; 600];
        rig.r.render(&mut mono, 1);
        assert!((mono[599] - 0.3).abs() < 1e-6);
        let mut six = vec![9.0; 6 * 10];
        rig.r.render(&mut six, 6);
        assert_eq!(&six[..6], &[0.4, 0.2, 0.0, 0.0, 0.0, 0.0]);
    }
}
