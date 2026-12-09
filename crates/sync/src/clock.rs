//! Estimarea offset-ului de ceas în stil NTP (modelul Jellyfin SyncPlay).
//!
//! # Problema
//!
//! Fiecare calculator are ceasul lui. Ca toți să pornească piesa „la ora de
//! server 10.000", fiecare trebuie să știe cât e ACUM ora serverului.
//!
//! # Schimbul Ping/Pong (4 momente)
//!
//! ```text
//!   client          server
//!   t0 ──── Ping ────► t1        t0, t3: pe ceasul clientului
//!   t3 ◄─── Pong ──── t2        t1, t2: pe ceasul serverului
//! ```
//!
//! - `rtt = (t3 − t0) − (t2 − t1)`: timpul total pe drum, fără timpul cât
//!   serverul a procesat mesajul.
//! - `offset = ((t1 − t0) + (t2 − t3)) / 2`: cu cât e ceasul serverului
//!   înaintea celui local, presupunând că drumul dus durează cât drumul întors.
//!
//! Dacă dusul și întorsul diferă, offset-ul greșește cu cel mult `rtt / 2`
//! (cazul extrem: tot drumul a fost doar într-o direcție).
//!
//! # De ce RTT-ul MINIM și nu media?
//!
//! Întârzierea din rețea nu e „zgomot simetric" în jurul unei valori
//! corecte. Ea e un drum minim (fizica: cabluri, routere), plus întârzieri
//! în plus: cozi în router, Wi-Fi ocupat, un download în fundal, procesorul
//! care doarme. Întârzierile astea doar ADAUGĂ timp, de cele mai multe ori
//! doar într-o singură direcție, și strică exact presupunerea „dus = întors".
//!
//! - Un eșantion cu RTT mic a prins rețeaua liberă: a avut puțin loc pentru
//!   asimetrie, deci eroarea lui maximă (`rtt / 2`) e mică.
//! - Media amestecă eșantioanele bune cu cele stricate. Un singur Ping
//!   blocat 500 ms într-o direcție mută offset-ul mediu cu zeci de ms.
//!
//! Analogie: vrei să afli cât durează drumul spre facultate. Unele zile ai
//! prins toate semafoarele pe roșu. Cea mai bună estimare a drumului
//! „curat" e cea mai rapidă zi, nu media zilelor.
//!
//! Păstrăm doar ultimele 8 eșantioane, ca o măsurătoare veche (făcută pe
//! altă rețea, sau înainte ca ceasul local să derive) să iasă din calcul.
//!
//! # Ceasul care derivă
//!
//! Cristalul de cuarț din calculator nu bate perfect: poate merge cu
//! 10–50 milionimi (ppm) mai repede sau mai încet. 50 ppm înseamnă 0,5 ms
//! la fiecare 10 secunde. Așa că un eșantion excelent, dar vechi de un
//! minut, poate fi deja depășit. Nu alegem deci RTT-ul minim „orb", ci
//! eșantionul cu cea mai mică eroare POSIBILĂ:
//!
//! ```text
//! eroare_maximă = rtt / 2  +  vârsta_eșantionului × deriva_maximă
//! ```
//!
//! Fără derivă, asta e exact „RTT-ul minim"; cu derivă, un eșantion proaspăt
//! câștigă în fața unuia puțin mai bun, dar mult mai vechi.

use std::collections::VecDeque;
use std::time::Duration;

/// Un schimb Ping/Pong: cele 4 momente, în milisecunde.
/// `t0`, `t3` pe ceasul local; `t1`, `t2` pe ceasul serverului.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    pub t0: u64,
    pub t1: u64,
    pub t2: u64,
    pub t3: u64,
}

impl Sample {
    /// Cât e ceasul serverului înaintea celui local (ms; poate fi negativ).
    pub fn offset_ms(&self) -> f64 {
        let (t0, t1, t2, t3) = self.signed();
        ((t1 - t0) + (t2 - t3)) as f64 / 2.0
    }

    /// Timpul petrecut pe rețea, dus-întors (ms).
    pub fn rtt_ms(&self) -> f64 {
        let (t0, t1, t2, t3) = self.signed();
        // Cu rezoluție de 1 ms, un RTT foarte mic poate ieși ușor negativ.
        (((t3 - t0) - (t2 - t1)) as f64).max(0.0)
    }

    fn signed(&self) -> (i64, i64, i64, i64) {
        (
            self.t0 as i64,
            self.t1 as i64,
            self.t2 as i64,
            self.t3 as i64,
        )
    }

    /// Un eșantion e plauzibil dacă timpul local a mers înainte și serverul
    /// n-a „răspuns înainte să primească".
    fn is_valid(&self) -> bool {
        self.t3 >= self.t0 && self.t2 >= self.t1
    }
}

/// Setările estimatorului.
#[derive(Debug, Clone, Copy)]
pub struct ClockConfig {
    /// Câte eșantioane recente păstrăm (SyncPlay: 8).
    pub window: usize,
    /// După câte eșantioane considerăm estimarea stabilă.
    pub stable_after: usize,
    /// Intervalul dintre Ping-uri cât timp estimarea nu e stabilă.
    pub fast_interval: Duration,
    /// Intervalul dintre Ping-uri după ce estimarea e stabilă.
    pub slow_interval: Duration,
    /// Deriva maximă presupusă a ceasului local față de server, în ppm
    /// (milionimi). Penalizează eșantioanele vechi.
    pub max_drift_ppm: f64,
}

impl Default for ClockConfig {
    fn default() -> Self {
        Self {
            window: 8,
            stable_after: 5,
            fast_interval: Duration::from_secs(1),
            slow_interval: Duration::from_secs(10),
            max_drift_ppm: 50.0,
        }
    }
}

/// Estimatorul offset-ului de ceas.
#[derive(Debug, Clone)]
pub struct ClockSync {
    config: ClockConfig,
    samples: VecDeque<Sample>,
    /// RTT-ul ultimului eșantion (pentru afișare: „ping 23 ms").
    last_rtt_ms: Option<f64>,
}

impl Default for ClockSync {
    fn default() -> Self {
        Self::new(ClockConfig::default())
    }
}

impl ClockSync {
    pub fn new(config: ClockConfig) -> Self {
        Self {
            samples: VecDeque::with_capacity(config.window),
            config,
            last_rtt_ms: None,
        }
    }

    /// Adaugă un eșantion. Întoarce `false` dacă e imposibil (ex. ceasul
    /// local a sărit înapoi) și a fost ignorat.
    pub fn add(&mut self, sample: Sample) -> bool {
        if !sample.is_valid() {
            return false;
        }
        if self.samples.len() == self.config.window {
            self.samples.pop_front();
        }
        self.last_rtt_ms = Some(sample.rtt_ms());
        self.samples.push_back(sample);
        true
    }

    /// Uită tot (ex. după reconectare: poate fi altă rețea, alt drum).
    pub fn reset(&mut self) {
        self.samples.clear();
        self.last_rtt_ms = None;
    }

    /// Eroarea maximă posibilă a unui eșantion, văzută din momentul celui
    /// mai nou eșantion: `rtt/2 + vârstă × derivă`.
    fn worst_case_error(&self, s: &Sample, newest_t3: u64) -> f64 {
        let age_ms = newest_t3.saturating_sub(s.t3) as f64;
        s.rtt_ms() / 2.0 + age_ms * self.config.max_drift_ppm * 1e-6
    }

    /// Eșantionul ales: cel cu cea mai mică eroare posibilă (practic, RTT-ul
    /// minim, penalizat ușor pentru vechime). La egalitate, cel mai recent.
    fn best(&self) -> Option<&Sample> {
        let newest = self.samples.back()?.t3;
        self.samples.iter().rev().min_by(|a, b| {
            self.worst_case_error(a, newest)
                .total_cmp(&self.worst_case_error(b, newest))
        })
    }

    /// Offset-ul estimat: `ceas_server ≈ ceas_local + offset` (ms).
    pub fn offset_ms(&self) -> Option<f64> {
        self.best().map(Sample::offset_ms)
    }

    /// RTT-ul eșantionului folosit (cel mai mic din fereastră).
    pub fn min_rtt_ms(&self) -> Option<f64> {
        self.best().map(Sample::rtt_ms)
    }

    /// RTT-ul ultimei măsurători.
    pub fn last_rtt_ms(&self) -> Option<f64> {
        self.last_rtt_ms
    }

    /// Eroarea maximă posibilă a offset-ului (ms): jumătate din RTT-ul
    /// eșantionului folosit (cazul în care tot drumul a fost într-o direcție),
    /// plus deriva acumulată de atunci.
    pub fn error_bound_ms(&self) -> Option<f64> {
        let newest = self.samples.back()?.t3;
        self.best().map(|s| self.worst_case_error(s, newest))
    }

    /// Câte eșantioane sunt în fereastră.
    pub fn sample_count(&self) -> usize {
        self.samples.len()
    }

    /// Avem destule eșantioane ca să ne bazăm pe estimare?
    pub fn is_stable(&self) -> bool {
        self.samples.len() >= self.config.stable_after
    }

    /// Cât să așteptăm până la următorul Ping: des la început (1 s),
    /// rar după ce estimarea s-a stabilizat (10 s).
    pub fn next_ping_interval(&self) -> Duration {
        if self.is_stable() {
            self.config.slow_interval
        } else {
            self.config.fast_interval
        }
    }

    /// Traduce un moment local în ora serverului (ms).
    pub fn local_to_server(&self, local_ms: f64) -> Option<f64> {
        self.offset_ms().map(|o| local_ms + o)
    }

    /// Traduce un moment de pe ceasul serverului în ora locală (ms).
    pub fn server_to_local(&self, server_ms: f64) -> Option<f64> {
        self.offset_ms().map(|o| server_ms - o)
    }
}

#[cfg(test)]
mod tests;
