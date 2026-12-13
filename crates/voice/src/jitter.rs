//! Jitter buffer-ul: transformă pachete care sosesc neregulat într-un șir de
//! cadre exact din 20 în 20 ms.
//!
//! # Problema
//!
//! Cine vorbește trimite un pachet la fiecare 20 ms. Rețeaua îl livrează însă
//! când poate: unul după 18 ms, altul după 45, două deodată, unul deloc, două
//! în ordine inversă. Dacă am reda fiecare pachet cum sosește, vocea ar
//! „sughița". Așa că le ținem puțin într-o coadă și începem redarea cu o mică
//! întârziere: un pachet care întârzie mai puțin decât rezerva încă ajunge la
//! timp.
//!
//! ```text
//! trimise:   1  2  3  4  5  6
//! sosite:    1  2     4 3 5        6      (neregulat, 3 și 4 inversate)
//! redate:          1  2  3  4  5  6       (regulat, cu o mică întârziere)
//! ```
//!
//! # Cât de mare e rezerva (adaptiv, 40–120 ms)
//!
//! Prea mică: se pierd pachete. Prea mare: conversația devine greoaie. De
//! aceea o măsurăm: pentru fiecare pachet calculăm cu cât a întârziat față de
//! cel mai rapid pachet recent și luăm a 95-a percentilă (adică rezerva
//! acoperă 95% din pachete), plus un cadru. Restul de 5% le acoperă ascunderea
//! pierderilor. Rezerva nouă se aplică la începutul următoarei fraze, când
//! nu se aude.
//!
//! # Când lipsește un pachet
//!
//! 1. **FEC**: fiecare pachet Opus poartă și o copie la calitate redusă a
//!    cadrului DINAINTE. Dacă lipsește 5, dar a sosit 6, refacem 5 din 6.
//! 2. **PLC** (packet loss concealment): fără FEC, Opus „ghicește" cadrul
//!    lipsă prelungind sunetul de dinainte, din ce în ce mai încet.
//! 3. Dacă nu mai vine nimic, după câteva cadre tăcem și așteptăm fraza
//!    următoare.
//!
//! # Pierdere sau pauză?
//!
//! Cât nu vorbești, nu trimitem nimic. Le deosebim din antet: secvența crește
//! doar la pachetele trimise, timestamp-ul crește mereu. Gol în secvență =
//! pierdere (FEC/PLC); gol doar în timestamp = pauză.
//!
//! Modulul e logică pură: primește timpul ca parametru și nu știe de rețea
//! sau de Opus, deci se poate testa cu rețele simulate.

use natrix_protocol::voice::VOICE_FRAME;
use std::collections::{BTreeMap, VecDeque};

/// Durata unui cadru (ms).
pub const FRAME_MS: f64 = 20.0;
const FRAME: i64 = VOICE_FRAME as i64;

#[derive(Debug, Clone, Copy)]
pub struct JitterConfig {
    pub min_ms: f64,
    pub max_ms: f64,
    /// Câte cadre lipsă ascundem la rând înainte să tăcem.
    pub max_conceal: u32,
}

impl Default for JitterConfig {
    fn default() -> Self {
        Self {
            min_ms: 40.0,
            max_ms: 120.0,
            max_conceal: 5,
        }
    }
}

/// Ce trebuie redat în următoarele 20 ms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Playout {
    /// Un pachet sosit: se decodează normal.
    Packet(Vec<u8>),
    /// Pachetul s-a pierdut, dar cel următor (dat aici) îi conține copia FEC.
    Fec(Vec<u8>),
    /// Pierdut fără copie: Opus îl ascunde (PLC).
    Conceal,
    /// Pauză în vorbire, între două pachete ale aceleiași fraze.
    Gap,
    /// Nimeni nu vorbește (sau încă adunăm rezerva).
    Silence,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JitterStats {
    pub received: u64,
    /// Sosite după ce le trecuse rândul.
    pub late: u64,
    /// Refăcute din FEC / ascunse cu PLC.
    pub recovered: u64,
    pub concealed: u64,
    /// Cadre sărite ca să scadă întârzierea acumulată.
    pub skipped: u64,
}

impl JitterStats {
    pub fn add(&mut self, other: Self) {
        self.received += other.received;
        self.late += other.late;
        self.recovered += other.recovered;
        self.concealed += other.concealed;
        self.skipped += other.skipped;
    }
}

struct Packet {
    ts: i64,
    payload: Vec<u8>,
}

enum State {
    /// Adunăm rezerva; `since` = sosirea primului pachet al frazei.
    Waiting {
        since: Option<f64>,
    },
    Playing,
}

pub struct JitterBuffer {
    config: JitterConfig,
    packets: BTreeMap<i64, Packet>,
    state: State,
    /// Ultimele secvență și timestamp „desfășurate" (u16/u32 se rotesc).
    last_seq: Option<i64>,
    last_ts: i64,
    /// Secvența și timestamp-ul următorului cadru de redat.
    next_seq: i64,
    play_ts: i64,
    /// Timpul de tranzit al pachetelor recente (ms, cu o origine oarecare).
    transits: VecDeque<f64>,
    target_ms: f64,
    conceal_run: u32,
    /// Cadre de umplutură date cât rezerva era goală. Dacă se dovedește că
    /// țineau locul unor pachete pierdute, nu le mai umplem a doua oară
    /// (altfel fiecare pierdere ar mări întârzierea cu 20 ms).
    stalled: i64,
    /// De câte cadre la rând rezerva e mult peste țintă.
    excess_run: u32,
    stats: JitterStats,
}

/// Câte pachete folosim pentru măsurarea jitter-ului (~4 s de vorbire).
const WINDOW: usize = 200;
/// Un salt mai mare de atât în secvență = alt flux, o luăm de la capăt.
const MAX_JUMP: i64 = 500;
/// După atâtea cadre (0,5 s) cu rezerva mult prea mare, sărim câte un cadru.
const EXCESS_FRAMES: u32 = 25;

impl Default for JitterBuffer {
    fn default() -> Self {
        Self::new(JitterConfig::default())
    }
}

impl JitterBuffer {
    pub fn new(config: JitterConfig) -> Self {
        Self {
            config,
            packets: BTreeMap::new(),
            state: State::Waiting { since: None },
            last_seq: None,
            last_ts: 0,
            next_seq: i64::MIN,
            play_ts: 0,
            transits: VecDeque::with_capacity(WINDOW),
            target_ms: config.min_ms,
            conceal_run: 0,
            stalled: 0,
            excess_run: 0,
            stats: JitterStats::default(),
        }
    }

    /// Rezerva țintă curentă (ms).
    pub fn target_ms(&self) -> f64 {
        self.target_ms
    }

    pub fn stats(&self) -> JitterStats {
        self.stats
    }

    /// Nu se aude nimic și nu așteaptă nimic.
    pub fn is_idle(&self) -> bool {
        self.packets.is_empty() && matches!(self.state, State::Waiting { .. })
    }

    /// A sosit un pachet la momentul local `now_ms`.
    pub fn push(&mut self, seq: u16, timestamp: u32, payload: &[u8], now_ms: f64) {
        // Desfășurăm contoarele: diferența față de ultimul, cu semn.
        let (mut seq, mut ts) = match self.last_seq {
            Some(last) => (
                last + i64::from(seq.wrapping_sub(last as u16) as i16),
                self.last_ts + i64::from(timestamp.wrapping_sub(self.last_ts as u32) as i32),
            ),
            None => (i64::from(seq), i64::from(timestamp)),
        };
        if self.last_seq.is_some_and(|l| (seq - l).abs() > MAX_JUMP) {
            let stats = self.stats;
            *self = Self::new(self.config);
            self.stats = stats;
            (seq, ts) = (i64::from(seq as u16), i64::from(timestamp));
        }
        if self.last_seq.is_none_or(|l| seq > l) {
            self.last_seq = Some(seq);
            self.last_ts = ts;
        }
        self.stats.received += 1;
        self.measure(now_ms - ts as f64 / 48.0);

        if seq < self.next_seq {
            self.stats.late += 1;
            return;
        }
        if let State::Waiting { since } = &mut self.state {
            since.get_or_insert(now_ms);
        }
        self.packets.entry(seq).or_insert_with(|| Packet {
            ts,
            payload: payload.to_vec(),
        });
    }

    /// Actualizează ținta: percentila 95 a întârzierilor relative + un cadru.
    fn measure(&mut self, transit: f64) {
        if self.transits.len() == WINDOW {
            self.transits.pop_front();
        }
        self.transits.push_back(transit);
        // La fiecare 10 pachete ajunge (și la primele, cât învățăm).
        if self.transits.len() >= 20 && !self.stats.received.is_multiple_of(10) {
            return;
        }
        let mut sorted: Vec<f64> = self.transits.iter().copied().collect();
        sorted.sort_by(f64::total_cmp);
        let p95 = sorted[(sorted.len() - 1) * 95 / 100] - sorted[0];
        self.target_ms = (p95 + FRAME_MS).clamp(self.config.min_ms, self.config.max_ms);
    }

    /// Cât audio e în rezervă, de la poziția de redare (ms).
    pub fn depth_ms(&self) -> f64 {
        let Some(last) = self.packets.values().next_back() else {
            return 0.0;
        };
        let from = match self.state {
            State::Playing => self.play_ts,
            State::Waiting { .. } => self.packets.values().next().map_or(0, |p| p.ts),
        };
        (last.ts + FRAME - from) as f64 / 48.0
    }

    /// Următoarele 20 ms. Se cheamă în ritmul plăcii de sunet.
    pub fn pop(&mut self, now_ms: f64) -> Playout {
        if let State::Waiting { since } = self.state {
            let Some(since) = since else {
                return Playout::Silence;
            };
            // Pornim când avem rezerva, sau când a trecut oricum atâta timp
            // (o frază poate avea un singur pachet).
            if self.depth_ms() < self.target_ms && now_ms - since < self.target_ms {
                return Playout::Silence;
            }
            let Some((&seq, first)) = self.packets.first_key_value() else {
                self.state = State::Waiting { since: None };
                return Playout::Silence;
            };
            self.next_seq = seq;
            self.play_ts = first.ts;
            self.conceal_run = 0;
            self.stalled = 0;
            self.excess_run = 0;
            self.state = State::Playing;
        }
        self.drop_excess();

        let Some((&seq, first)) = self.packets.first_key_value() else {
            // Rezerva s-a golit: sau întârzie, sau s-a terminat fraza. Nu
            // avansăm poziția: dacă pachetul mai vine, îl redăm (rezerva a
            // crescut singură cu cât am așteptat).
            self.conceal_run += 1;
            if self.conceal_run > self.config.max_conceal {
                self.state = State::Waiting { since: None };
                return Playout::Silence;
            }
            self.stalled += 1;
            return Playout::Conceal;
        };
        let lost = seq - self.next_seq;
        if self.stalled > 0 {
            // Cadrele de umplutură au acoperit deja o parte din gol; ultimul
            // cadru pierdut rămâne pentru FEC.
            let gap = (first.ts - self.play_ts) / FRAME - i64::from(lost > 0);
            let covered = self.stalled.min(gap).max(0);
            self.play_ts += covered * FRAME;
            if lost > 0 {
                self.stats.concealed += covered as u64;
            }
            self.stalled = 0;
        }

        if seq == self.next_seq && first.ts <= self.play_ts {
            self.conceal_run = 0;
            let (_, p) = self.packets.pop_first().expect("există");
            self.next_seq = seq + 1;
            self.play_ts = p.ts + FRAME;
            return Playout::Packet(p.payload);
        }

        let frames_until = (first.ts - self.play_ts) / FRAME;
        self.play_ts += FRAME;
        if lost == 0 {
            // Pauză (nimic pierdut). Una lungă închide fraza: cât tăcem,
            // strângem din nou rezerva potrivită.
            self.conceal_run += 1;
            if self.conceal_run > self.config.max_conceal && frames_until > 2 {
                self.state = State::Waiting {
                    since: Some(now_ms),
                };
                return Playout::Silence;
            }
            return Playout::Gap;
        }
        // Pachete pierdute înaintea lui `seq`. Cele dintr-o pauză nu se pot
        // deosebi, dar le tratăm la fel: cadrele până la `first`.
        if frames_until <= 1 {
            self.next_seq = seq;
            self.play_ts = first.ts;
            self.stats.recovered += 1;
            self.conceal_run = 0;
            return Playout::Fec(first.payload.clone());
        }
        self.conceal_run += 1;
        self.stats.concealed += 1;
        if self.conceal_run > self.config.max_conceal {
            // Gol lung: nu are rost să așteptăm, reluăm de la ce avem.
            self.next_seq = seq;
            self.play_ts = first.ts;
            return Playout::Silence;
        }
        Playout::Conceal
    }

    /// Dacă rezerva a crescut mult peste țintă (după un blocaj al rețelei,
    /// sau fiindcă ceasul celuilalt merge mai repede), sărim cadre ca să
    /// revenim la o conversație „în timp real".
    fn drop_excess(&mut self) {
        let excess = self.depth_ms() - self.target_ms;
        if excess > self.config.max_ms {
            // Mult prea mult (rafală după un blocaj): direct la țintă.
            while self.depth_ms() > self.target_ms + FRAME_MS && self.skip_one() {}
            self.excess_run = 0;
        } else if excess > 2.0 * FRAME_MS {
            self.excess_run += 1;
            if self.excess_run > EXCESS_FRAMES {
                self.skip_one();
                self.excess_run = 0;
            }
        } else {
            self.excess_run = 0;
        }
    }

    fn skip_one(&mut self) -> bool {
        if self.packets.len() < 2 {
            return false;
        }
        let Some((seq, p)) = self.packets.pop_first() else {
            return false;
        };
        self.next_seq = seq + 1;
        self.play_ts = p.ts + FRAME;
        self.stats.skipped += 1;
        true
    }
}

#[cfg(test)]
#[path = "jitter_tests.rs"]
mod tests;
