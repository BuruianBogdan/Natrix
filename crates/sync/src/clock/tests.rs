//! Teste cu o rețea și un ceas simulate: știm offset-ul ADEVĂRAT, deci putem
//! măsura exact cât greșește estimarea.

use super::*;

/// Generator pseudo-aleator simplu și determinist (aceleași numere la
/// fiecare rulare), ca testele să nu fie „uneori roșii".
struct Rng(u64);

impl Rng {
    fn f64(&mut self) -> f64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Întârziere suplimentară de tip „coadă": de obicei mică, uneori mare
    /// (distribuție exponențială cu media dată).
    fn exp(&mut self, mean: f64) -> f64 {
        -mean * (1.0 - self.f64()).ln()
    }
}

/// O direcție a rețelei: drum minim + întârzieri aleatoare + vârfuri rare.
#[derive(Clone, Copy)]
struct Path {
    base_ms: f64,
    jitter_mean_ms: f64,
    spike_prob: f64,
    spike_ms: f64,
}

impl Path {
    fn fixed(base_ms: f64) -> Self {
        Self {
            base_ms,
            jitter_mean_ms: 0.0,
            spike_prob: 0.0,
            spike_ms: 0.0,
        }
    }

    fn delay(&self, rng: &mut Rng) -> f64 {
        let mut d = self.base_ms;
        if self.jitter_mean_ms > 0.0 {
            d += rng.exp(self.jitter_mean_ms);
        }
        if rng.f64() < self.spike_prob {
            d += self.spike_ms * (0.5 + rng.f64());
        }
        d
    }
}

/// Lumea simulată: ceasul local, ceasul serverului și rețeaua dintre ele.
struct World {
    /// Ora locală curentă (ms, cu fracțiuni).
    local: f64,
    /// ceas_server = ceas_local × (1 + drift) + offset
    offset_ms: f64,
    drift_ppm: f64,
    up: Path,
    down: Path,
    rng: Rng,
}

impl World {
    fn new(offset_ms: f64, up: Path, down: Path) -> Self {
        Self {
            local: 1_000_000.0,
            offset_ms,
            drift_ppm: 0.0,
            up,
            down,
            rng: Rng(0x9E37_79B9_7F4A_7C15),
        }
    }

    fn server_at(&self, local: f64) -> f64 {
        local * (1.0 + self.drift_ppm * 1e-6) + self.offset_ms
    }

    /// Offset-ul adevărat în momentul de acum.
    fn true_offset(&self) -> f64 {
        self.server_at(self.local) - self.local
    }

    /// Un schimb Ping/Pong complet. Timpii sunt rotunjiți la ms întregi,
    /// exact ca în protocol.
    fn exchange(&mut self) -> Sample {
        let t0 = self.local;
        let d_up = self.up.delay(&mut self.rng);
        let processing = 0.1 + self.rng.f64() * 0.9;
        let d_down = self.down.delay(&mut self.rng);
        let t1 = self.server_at(t0 + d_up);
        let t2 = self.server_at(t0 + d_up + processing);
        let t3 = t0 + d_up + processing + d_down;
        self.local = t3;
        Sample {
            t0: t0 as u64,
            t1: t1 as u64,
            t2: t2 as u64,
            t3: t3 as u64,
        }
    }

    fn wait(&mut self, d: Duration) {
        self.local += d.as_secs_f64() * 1000.0;
    }
}

/// Rulează `n` schimburi la intervalele recomandate de estimator și întoarce
/// erorile (|estimat − adevărat|) măsurate după ce estimarea e stabilă.
fn run(world: &mut World, sync: &mut ClockSync, n: usize) -> Vec<f64> {
    let mut errors = Vec::new();
    for _ in 0..n {
        let s = world.exchange();
        sync.add(s);
        if sync.is_stable() {
            errors.push((sync.offset_ms().unwrap() - world.true_offset()).abs());
        }
        world.wait(sync.next_ping_interval());
    }
    errors
}

struct Stats {
    mean: f64,
    p95: f64,
    max: f64,
}

fn stats(errors: &[f64]) -> Stats {
    let mut v = errors.to_vec();
    v.sort_by(f64::total_cmp);
    Stats {
        mean: v.iter().sum::<f64>() / v.len() as f64,
        p95: v[(v.len() as f64 * 0.95) as usize - 1],
        max: *v.last().unwrap(),
    }
}

// --------------------------------------------------------------- teste

#[test]
fn formulele_ntp_pe_un_exemplu_de_mana() {
    // Serverul e cu 1000 ms înainte. Dus 20 ms, procesare 5 ms, întors 20 ms.
    // t0 = 0 (local) -> t1 = 0 + 20 + 1000 = 1020 (server)
    // t2 = 1025 (server) -> t3 = 5 + 20 + 20 = 45 (local)
    let s = Sample {
        t0: 0,
        t1: 1020,
        t2: 1025,
        t3: 45,
    };
    assert_eq!(s.rtt_ms(), 40.0, "45 total − 5 procesare");
    assert_eq!(s.offset_ms(), 1000.0);
}

#[test]
fn retea_perfecta_da_offsetul_exact() {
    let mut w = World::new(12_345.6, Path::fixed(20.0), Path::fixed(20.0));
    let mut sync = ClockSync::default();
    let errors = run(&mut w, &mut sync, 20);
    // Singura eroare: rotunjirea la milisecunde întregi.
    assert!(stats(&errors).max <= 1.0, "{}", stats(&errors).max);
}

#[test]
fn offset_negativ_si_mare() {
    // Clientul rulează de 5 ore, serverul abia de 2: ceasul (monoton al)
    // serverului e cu ~3 ore „în urmă" față de cel local.
    let mut w = World::new(-10_800_000.0, Path::fixed(5.0), Path::fixed(5.0));
    w.local = 18_000_000.0;
    let mut sync = ClockSync::default();
    run(&mut w, &mut sync, 10);
    assert!((sync.offset_ms().unwrap() - w.true_offset()).abs() <= 1.0);
}

#[test]
fn jitter_obisnuit_eroare_de_cativa_ms() {
    // Internet obișnuit: 15 ms minim pe sens + întârzieri aleatoare (media 10 ms).
    let path = Path {
        base_ms: 15.0,
        jitter_mean_ms: 10.0,
        spike_prob: 0.0,
        spike_ms: 0.0,
    };
    let mut w = World::new(5_000.0, path, path);
    let mut sync = ClockSync::default();
    let st = stats(&run(&mut w, &mut sync, 300));
    assert!(st.mean < 3.0, "media erorii {:.2} ms", st.mean);
    assert!(st.max < 8.0, "eroarea maximă {:.2} ms", st.max);
}

#[test]
fn esantioanele_aberante_nu_strica_estimarea() {
    // 30% din Ping-uri se blochează 250–750 ms într-o singură direcție.
    let spiky = Path {
        base_ms: 20.0,
        jitter_mean_ms: 3.0,
        spike_prob: 0.3,
        spike_ms: 500.0,
    };
    let mut w = World::new(-777.0, spiky, Path::fixed(20.0));
    let mut sync = ClockSync::default();
    let min_rtt_errors = run(&mut w, &mut sync, 200);

    // Comparație: aceeași rețea, dar estimare prin MEDIA ultimelor 8.
    let mut w2 = World::new(-777.0, spiky, Path::fixed(20.0));
    let mut window: VecDeque<Sample> = VecDeque::new();
    let mut mean_errors = Vec::new();
    for _ in 0..200 {
        window.push_back(w2.exchange());
        if window.len() > 8 {
            window.pop_front();
        }
        let mean = window.iter().map(Sample::offset_ms).sum::<f64>() / window.len() as f64;
        mean_errors.push((mean - w2.true_offset()).abs());
        w2.wait(Duration::from_secs(1));
    }

    let ours = stats(&min_rtt_errors);
    let naive = stats(&mean_errors);
    assert!(ours.max < 5.0, "RTT minim: max {:.2} ms", ours.max);
    assert!(
        naive.mean > 20.0,
        "media ar fi greșit cu {:.2} ms în medie",
        naive.mean
    );
}

#[test]
fn asimetria_constanta_e_limita_teoretica() {
    // Dus 40 ms, întors 10 ms: nicio metodă nu poate vedea asta din 4 timpi.
    // Eroarea e exact (40 − 10) / 2 = 15 ms, iar marginea raportată o acoperă.
    let mut w = World::new(1_000.0, Path::fixed(40.0), Path::fixed(10.0));
    let mut sync = ClockSync::default();
    run(&mut w, &mut sync, 10);
    let err = (sync.offset_ms().unwrap() - w.true_offset()).abs();
    assert!((err - 15.0).abs() <= 1.5, "eroare {err}");
    assert!(sync.error_bound_ms().unwrap() >= err);
}

#[test]
fn ceasul_local_care_deriva_lent_e_urmarit() {
    // 50 ppm = 3 ms pe minut; 2 ore de redare cu Ping la 10 s.
    let path = Path {
        base_ms: 10.0,
        jitter_mean_ms: 4.0,
        spike_prob: 0.05,
        spike_ms: 200.0,
    };
    let mut w = World::new(2_000.0, path, path);
    w.drift_ppm = 50.0;
    let mut sync = ClockSync::default();
    let errors = run(&mut w, &mut sync, 720);
    let st = stats(&errors);
    // Offset-ul adevărat s-a mutat cu ~360 ms în 2 ore; estimarea îl urmează.
    assert!(st.max < 6.0, "eroarea maximă {:.2} ms", st.max);

    // Fără penalizarea vechimii (deriva presupusă 0), un eșantion vechi
    // „excelent" ar fi păstrat prea mult și eroarea ar crește.
    let mut w2 = World::new(2_000.0, path, path);
    w2.drift_ppm = 50.0;
    let mut naive = ClockSync::new(ClockConfig {
        max_drift_ppm: 0.0,
        ..ClockConfig::default()
    });
    let naive_st = stats(&run(&mut w2, &mut naive, 720));
    assert!(
        st.mean < naive_st.mean,
        "medie {:.2} vs {:.2}",
        st.mean,
        naive_st.mean
    );
    assert!(
        st.p95 <= naive_st.p95,
        "p95 {:.2} vs {:.2}",
        st.p95,
        naive_st.p95
    );
}

#[test]
fn ping_des_la_inceput_apoi_rar() {
    let mut w = World::new(0.0, Path::fixed(10.0), Path::fixed(10.0));
    let mut sync = ClockSync::default();
    assert_eq!(sync.next_ping_interval(), Duration::from_secs(1));
    assert!(sync.offset_ms().is_none());
    for i in 1..=5 {
        sync.add(w.exchange());
        let expected = if i < 5 { 1 } else { 10 };
        assert_eq!(
            sync.next_ping_interval(),
            Duration::from_secs(expected),
            "după {i}"
        );
    }
    assert!(sync.is_stable());

    // După reconectare o luăm de la capăt, cu Ping-uri dese.
    sync.reset();
    assert!(!sync.is_stable());
    assert_eq!(sync.next_ping_interval(), Duration::from_secs(1));
    assert!(sync.offset_ms().is_none());
}

#[test]
fn fereastra_pastreaza_doar_ultimele_8() {
    let mut w = World::new(0.0, Path::fixed(10.0), Path::fixed(10.0));
    let mut sync = ClockSync::default();
    for _ in 0..20 {
        sync.add(w.exchange());
    }
    assert_eq!(sync.sample_count(), 8);
}

#[test]
fn conversii_local_server_dus_intors() {
    let mut sync = ClockSync::default();
    assert_eq!(sync.local_to_server(5.0), None, "fără eșantioane nu știm");
    sync.add(Sample {
        t0: 0,
        t1: 1020,
        t2: 1025,
        t3: 45,
    });
    assert_eq!(sync.local_to_server(100.0), Some(1100.0));
    assert_eq!(sync.server_to_local(1100.0), Some(100.0));
    let x = 123_456.75;
    assert_eq!(
        sync.server_to_local(sync.local_to_server(x).unwrap()),
        Some(x)
    );
}

#[test]
fn esantioanele_imposibile_sunt_ignorate() {
    let mut sync = ClockSync::default();
    // Ceasul local a sărit înapoi (t3 < t0).
    assert!(!sync.add(Sample {
        t0: 100,
        t1: 5,
        t2: 6,
        t3: 50
    }));
    // Serverul „a răspuns înainte să primească" (t2 < t1).
    assert!(!sync.add(Sample {
        t0: 0,
        t1: 10,
        t2: 5,
        t3: 20
    }));
    assert_eq!(sync.sample_count(), 0);
}

#[test]
fn rtt_negativ_din_rotunjire_devine_zero() {
    // Pe localhost, cu rezoluție de 1 ms, procesarea poate „depăși" drumul.
    let s = Sample {
        t0: 10,
        t1: 500,
        t2: 501,
        t3: 10,
    };
    assert_eq!(s.rtt_ms(), 0.0);
}

/// Raport de precizie pe rețele tipice. Rulează cu
/// `cargo test -p natrix-sync raport -- --nocapture` ca să vezi tabelul.
#[test]
fn raport_precizie() {
    let scenarios = [
        // nume, drum minim / sens, jitter mediu, prob. vârf, vârf, derivă ppm
        ("LAN cablu", 0.5, 0.3, 0.0, 0.0, 0.0),
        ("Wi-Fi acasă", 3.0, 4.0, 0.02, 80.0, 20.0),
        ("Internet UE", 15.0, 8.0, 0.05, 200.0, 30.0),
        ("Internet aglomerat", 25.0, 20.0, 0.15, 400.0, 50.0),
        ("4G mobil", 35.0, 25.0, 0.10, 500.0, 50.0),
    ];
    eprintln!(
        "\n{:<20} {:>10} {:>10} {:>10} {:>12}",
        "rețea", "medie", "p95", "max", "RTT minim"
    );
    for (name, base, jitter, spike_p, spike, drift) in scenarios {
        let path = Path {
            base_ms: base,
            jitter_mean_ms: jitter,
            spike_prob: spike_p,
            spike_ms: spike,
        };
        let mut w = World::new(3_600_000.0, path, path);
        w.drift_ppm = drift;
        let mut sync = ClockSync::default();
        let st = stats(&run(&mut w, &mut sync, 600));
        eprintln!(
            "{:<20} {:>7.2} ms {:>7.2} ms {:>7.2} ms {:>9.1} ms",
            name,
            st.mean,
            st.p95,
            st.max,
            2.0 * base
        );
        // Ținta din plan: sincronizare între clienți sub 50 ms; pe offset
        // vrem mult mai puțin, ca să rămână loc pentru latența audio.
        assert!(st.p95 < 15.0, "{name}: p95 {:.2} ms", st.p95);
        assert!(st.max < 30.0, "{name}: max {:.2} ms", st.max);
    }
}
