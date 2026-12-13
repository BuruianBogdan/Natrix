//! Testul de precizie: 3 clienți simulați, 10 minute de redare.
//!
//! Simularea folosește componentele REALE (`ClockSync`, `DriftController`,
//! `current_position`) și un timp virtual, deci rulează în câteva sute de ms
//! și dă mereu același rezultat. Fiecare client are:
//!
//! - rețeaua lui (drum minim, jitter, vârfuri rare de întârziere);
//! - ceasul de sistem al lui, care derivă față de server (ppm);
//! - placa de sunet a lui, care consumă eșantioanele puțin mai repede sau
//!   mai încet decât timpul real (alt cristal; aici apare drift-ul audio);
//! - latența ieșirii lui (cablu ~20 ms, Bluetooth ~220 ms) și offset-ul
//!   calibrat (cu o eroare de calibrare de câțiva ms).
//!
//! Măsurăm ce contează: poziția pe care o AUDE fiecare în același moment
//! real, și raportăm diferența maximă dintre clienți.
//!
//! `cargo test -p natrix-sync --test precision -- --nocapture` afișează raportul.

use natrix_protocol::{RoomPlayback, TrackId};
use natrix_sync::{
    ClockSync, Correction, DriftConfig, DriftController, Sample, current_position, low_power,
};

/// Pasul simulării (ms de timp real).
const DT: f64 = 5.0;
/// Cu cât în viitor programează serverul comenzile.
const LEAD: f64 = 300.0;
/// Verificarea drift-ului în client.
const DRIFT_EVERY: f64 = 500.0;
/// Sub această diferență, o comandă nouă nu face seek (ca în motorul audio).
const SEEK_TOLERANCE: f64 = 40.0;

struct Rng(u64);
impl Rng {
    fn f(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn exp(&mut self, mean: f64) -> f64 {
        -mean * (1.0 - self.f()).ln()
    }
}

#[derive(Clone, Copy)]
struct Net {
    base: f64,
    jitter: f64,
    spike_p: f64,
    spike: f64,
}

impl Net {
    fn delay(&self, rng: &mut Rng) -> f64 {
        let mut d = self.base + rng.exp(self.jitter);
        if rng.f() < self.spike_p {
            d += self.spike * (0.5 + rng.f());
        }
        d
    }
}

struct Profile {
    name: &'static str,
    net: Net,
    /// Ceasul de sistem față de server (ppm) și diferența de pornire (ms).
    clock_ppm: f64,
    clock_offset: f64,
    /// Placa de sunet față de timpul real (ppm).
    audio_ppm: f64,
    /// Latența reală a ieșirii și offset-ul calibrat (ms).
    output_latency: f64,
    calibrated: f64,
}

/// O ancoră care e „pe drum" spre client.
struct InFlight {
    anchor: RoomPlayback,
    arrives_at: f64,
}

struct Client {
    p: Profile,
    rng: Rng,
    clock: ClockSync,
    drift: DriftController,
    next_ping_local: f64,
    inbox: Vec<InFlight>,
    /// Ultima ancoră primită și momentul local la care se aplică.
    anchor: Option<RoomPlayback>,
    local_at: Option<f64>,
    applied: bool,
    applied_offset: Option<f64>,
    /// Starea plăcii de sunet.
    device_pos: f64,
    playing: bool,
    rate: f64,
    last_check: f64,
    seeks: u32,
    low_power: bool,
}

impl Client {
    fn new(p: Profile, seed: u64, low_power: bool) -> Self {
        Self {
            p,
            rng: Rng(seed),
            clock: ClockSync::default(),
            drift: DriftController::new(DriftConfig::default()),
            next_ping_local: 0.0,
            inbox: vec![],
            anchor: None,
            local_at: None,
            applied: false,
            applied_offset: None,
            device_pos: 0.0,
            playing: false,
            rate: 1.0,
            last_check: 0.0,
            seeks: 0,
            low_power,
        }
    }

    /// Ceasul local al clientului în momentul real `t` (serverul are ceasul = t).
    fn local(&self, t: f64) -> f64 {
        t * (1.0 + self.p.clock_ppm * 1e-6) + self.p.clock_offset
    }

    /// Un schimb Ping/Pong pornit acum (timpii rotunjiți la ms, ca în protocol).
    fn ping(&mut self, t: f64) {
        let up = self.p.net.delay(&mut self.rng);
        let processing = 0.2 + self.rng.f() * 0.6;
        let down = self.p.net.delay(&mut self.rng);
        let sample = Sample {
            t0: self.local(t) as u64,
            t1: (t + up) as u64,
            t2: (t + up + processing) as u64,
            t3: self.local(t + up + processing + down) as u64,
        };
        self.clock.add(sample);
        let interval = if self.low_power && self.clock.is_stable() {
            low_power::PING_INTERVAL
        } else {
            self.clock.next_ping_interval()
        };
        self.next_ping_local = self.local(t) + interval.as_millis() as f64;
        // Ca în aplicație: dacă estimarea s-a mutat vizibil, reprogramăm ancora.
        let offset = self.clock.offset_ms();
        let moved =
            matches!((self.applied_offset, offset), (Some(a), Some(b)) if (a - b).abs() > 5.0);
        if self.anchor.is_some() && (self.local_at.is_none() || moved) {
            self.schedule_current();
        }
    }

    /// Traduce ancora în momentul local (dacă ceasul e cunoscut).
    fn schedule_current(&mut self) {
        let Some(a) = &self.anchor else { return };
        let Some(offset) = self.clock.offset_ms() else {
            self.local_at = None; // amânăm până la primul offset
            return;
        };
        self.local_at = Some(a.at_server_ms as f64 - offset);
        self.applied = false;
        self.applied_offset = Some(offset);
    }

    /// Un pas de simulare.
    fn step(&mut self, t: f64) {
        let local = self.local(t);
        if local >= self.next_ping_local {
            self.ping(t);
        }
        // Mesajele de la server care au ajuns.
        let (arrived, waiting): (Vec<_>, Vec<_>) =
            self.inbox.drain(..).partition(|m| m.arrives_at <= t);
        self.inbox = waiting;
        for m in arrived {
            self.anchor = Some(m.anchor);
            self.schedule_current();
        }
        // Aplicarea ancorei la momentul ei (ca `apply` din motorul audio).
        if let (Some(a), Some(at)) = (&self.anchor, self.local_at)
            && !self.applied
            && local >= at
        {
            self.applied = true;
            let target = if a.paused {
                a.position_ms as f64
            } else {
                a.position_ms as f64 + (local - at) + self.p.calibrated
            };
            let close = (self.device_pos - target).abs() <= SEEK_TOLERANCE;
            if self.playing && !a.paused && close {
                // Ca `retime` din motorul audio: doar linia de timp se mută,
                // corecția de viteză în curs continuă.
            } else {
                if !close {
                    self.device_pos = target;
                }
                self.playing = !a.paused;
                self.rate = 1.0;
                self.drift.reset();
                self.last_check = local;
            }
        }
        // Placa de sunet consumă eșantioane cu propriul ceas.
        if self.playing {
            self.device_pos += DT * (1.0 + self.p.audio_ppm * 1e-6) * self.rate;
        }
        // Corecția de drift, la ~500 ms (pe ceasul local).
        let every = if self.low_power && self.rate == 1.0 {
            low_power::DRIFT_INTERVAL.as_millis() as f64
        } else {
            DRIFT_EVERY
        };
        if self.playing && self.applied && local - self.last_check >= every {
            self.last_check = local;
            let (a, at) = (self.anchor.as_ref().unwrap(), self.local_at.unwrap());
            let expected = a.position_ms as f64 + (local - at) + self.p.calibrated;
            match self.drift.update(expected, self.device_pos) {
                Correction::None => self.rate = 1.0,
                Correction::Rate(r) => self.rate = r,
                Correction::Seek(p) => {
                    self.device_pos = p as f64;
                    self.rate = 1.0;
                    self.seeks += 1;
                }
            }
        }
    }

    /// Poziția pe care o AUDE clientul acum (sunetul iese cu latența ieșirii).
    fn heard(&self) -> f64 {
        self.device_pos - self.p.output_latency * self.rate
    }

    fn reconnect(&mut self) {
        // Ca în `natrix-net`: conexiune nouă => ceasul se măsoară de la zero.
        self.clock.reset();
        self.next_ping_local = 0.0;
    }
}

struct Report {
    max: f64,
    p95: f64,
    mean: f64,
    seeks: u32,
}

/// Rulează scenariul complet cu pragurile date; `None` dezactivează corecția
/// (pentru comparație).
fn simulate(drift: Option<DriftConfig>, low_power: bool) -> (Report, Vec<String>) {
    let profiles = [
        Profile {
            name: "Ana (Wi-Fi, căști cu fir)",
            net: Net {
                base: 3.0,
                jitter: 4.0,
                spike_p: 0.02,
                spike: 80.0,
            },
            clock_ppm: 20.0,
            clock_offset: 5_000_000.0,
            audio_ppm: 35.0,
            output_latency: 20.0,
            calibrated: 0.0,
        },
        Profile {
            name: "Bob (internet UE, boxe)",
            net: Net {
                base: 15.0,
                jitter: 8.0,
                spike_p: 0.05,
                spike: 200.0,
            },
            clock_ppm: -40.0,
            clock_offset: -12_345.0,
            audio_ppm: -60.0,
            output_latency: 25.0,
            calibrated: 0.0,
        },
        Profile {
            name: "Cip (4G, căști Bluetooth)",
            net: Net {
                base: 35.0,
                jitter: 25.0,
                spike_p: 0.10,
                spike: 500.0,
            },
            clock_ppm: 50.0,
            clock_offset: 777_777.0,
            audio_ppm: 80.0,
            output_latency: 225.0,
            // Calibrat cu asistentul: 210 ms (≈15 ms eroare de calibrare).
            calibrated: 210.0,
        },
    ];
    let mut clients: Vec<Client> = profiles
        .into_iter()
        .enumerate()
        .map(|(i, p)| Client::new(p, 0x1234_5678 + i as u64 * 7919, low_power))
        .collect();
    let config = drift.unwrap_or(DriftConfig {
        dead_zone_ms: f64::MAX,
        seek_threshold_ms: f64::MAX,
        ..DriftConfig::default()
    });
    for c in &mut clients {
        c.drift = DriftController::new(config);
    }

    let id = TrackId::from_content(b"piesa");
    let mut anchor: Option<RoomPlayback> = None;
    let mut version = 0;
    let mut diffs: Vec<f64> = vec![];
    let mut log = vec![];
    // (moment real, ce face serverul); măsurăm doar în afara tranzițiilor.
    let events: [(f64, &str); 6] = [
        (5_000.0, "play"),
        (120_000.0, "pause"),
        (125_000.0, "resume"),
        (200_000.0, "seek"),
        (300_000.0, "reconnect"),
        (600_000.0, "end"),
    ];
    let mut quiet_until = f64::MAX;

    let mut t = 0.0;
    while t < 600_000.0 {
        t += DT;
        for &(at, what) in &events {
            if (t - at).abs() < DT / 2.0 {
                version += 1;
                let send_at = t + LEAD;
                let new_anchor = match what {
                    "play" => Some(RoomPlayback {
                        track_id: id,
                        queue_item_id: "q1".into(),
                        position_ms: 0,
                        at_server_ms: send_at as u64,
                        paused: false,
                        waiting: false,
                        version,
                    }),
                    "pause" | "resume" | "seek" => {
                        let a = anchor.clone().unwrap();
                        let pos = current_position(&a, send_at as u64);
                        Some(RoomPlayback {
                            position_ms: if what == "seek" { 30_000 } else { pos },
                            at_server_ms: send_at as u64,
                            paused: what == "pause",
                            version,
                            ..a
                        })
                    }
                    "reconnect" => {
                        // Cip pierde conexiunea 2 s, apoi primește snapshot-ul.
                        clients[2].reconnect();
                        let a = anchor.clone().unwrap();
                        clients[2].inbox.push(InFlight {
                            anchor: a,
                            arrives_at: t + 2_000.0,
                        });
                        None
                    }
                    _ => None,
                };
                if let Some(a) = new_anchor {
                    for c in &mut clients {
                        let d = c.p.net.delay(&mut c.rng);
                        c.inbox.push(InFlight {
                            anchor: a.clone(),
                            arrives_at: t + d,
                        });
                    }
                    anchor = Some(a);
                }
                // Primele 3 s după fiecare eveniment nu le măsurăm.
                quiet_until = t + 3_000.0;
                log.push(format!("{:>6.1} s: {what}", t / 1000.0));
            }
        }
        for c in &mut clients {
            c.step(t);
        }
        // Măsurăm la fiecare 100 ms, cât toți redau și nu suntem în tranziție.
        if (t % 100.0) < DT && t > quiet_until && clients.iter().all(|c| c.playing) {
            let heard: Vec<f64> = clients.iter().map(Client::heard).collect();
            if std::env::var("NATRIX_SIM_DEBUG").is_ok() && (t % 10_000.0) < DT {
                let a = anchor.as_ref().unwrap();
                let ideal = current_position(a, t as u64) as f64;
                eprintln!(
                    "t={:>5.0}s erori vs ideal: {:?}",
                    t / 1000.0,
                    heard
                        .iter()
                        .map(|h| ((h - ideal) * 10.0).round() / 10.0)
                        .collect::<Vec<_>>()
                );
            }
            let max = heard.iter().cloned().fold(f64::MIN, f64::max);
            let min = heard.iter().cloned().fold(f64::MAX, f64::min);
            diffs.push(max - min);
        }
    }

    diffs.sort_by(f64::total_cmp);
    let report = Report {
        max: *diffs.last().unwrap(),
        p95: diffs[(diffs.len() as f64 * 0.95) as usize],
        mean: diffs.iter().sum::<f64>() / diffs.len() as f64,
        seeks: clients.iter().map(|c| c.seeks).sum(),
    };
    for c in &clients {
        log.push(format!(
            "{:<28} offset estimat {:>+.1} ms (adevărat {:>+.1})",
            c.p.name,
            c.clock.offset_ms().unwrap_or(f64::NAN),
            // ceas_server = t, ceas_local = local(t) => offset = t − local(t)
            600_000.0 - c.local(600_000.0)
        ));
    }
    (report, log)
}

#[test]
fn trei_clienti_raman_sub_50_ms_unul_de_altul() {
    let (with, log) = simulate(Some(DriftConfig::default()), false);
    let (low, _) = simulate(Some(DriftConfig::default()), true);
    let (tight, _) = simulate(
        Some(DriftConfig {
            dead_zone_ms: 15.0,
            ..DriftConfig::default()
        }),
        false,
    );
    let (without, _) = simulate(None, false);
    eprintln!("\n--- Simulare: 3 clienți, 10 minute ---");
    for l in &log {
        eprintln!("{l}");
    }
    let line = |name: &str, r: &Report| {
        eprintln!(
            "{name:<34} max {:>5.1} ms   p95 {:>5.1} ms   medie {:>5.1} ms   seek-uri {}",
            r.max, r.p95, r.mean, r.seeks
        )
    };
    eprintln!();
    line("Corecție, prag 30 ms (implicit):", &with);
    line("La fel, în modul economic:", &low);
    line("Corecție, prag 15 ms:", &tight);
    line("Fără corecție de drift:", &without);
    // Ținta din plan: sub 50 ms între oricare doi clienți.
    assert!(
        with.max < 50.0,
        "diferența maximă {:.1} ms depășește 50 ms",
        with.max
    );
    assert!(
        low.max < 50.0,
        "în modul economic diferența maximă e {:.1} ms",
        low.max
    );
    assert!(without.max > with.max, "corecția chiar ajută");
}
