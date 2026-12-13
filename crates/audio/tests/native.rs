//! Teste pentru motorul propriu, fără placă de sunet: un dispozitiv fals
//! cheamă callback-ul în timp real și (opțional) înregistrează ce „se aude".

use natrix_audio::Output;
use natrix_audio::native::{Capture, DeviceChoice, NativeOutput};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

const RATE: u32 = 48_000;
const LATENCY: Duration = Duration::from_millis(20);

/// WAV stereo 16 biți cu un semnal dat (cadru -> valoare, aceeași pe ambele canale).
fn write_wav(path: &Path, rate: u32, frames: u32, f: impl Fn(u32) -> f32) {
    let mut data = Vec::new();
    for i in 0..frames {
        let v = (f(i).clamp(-1.0, 1.0) * 32767.0) as i16;
        data.extend_from_slice(&v.to_le_bytes());
        data.extend_from_slice(&v.to_le_bytes());
    }
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 4).to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
    wav.extend_from_slice(&data);
    std::fs::write(path, wav).unwrap();
}

fn sine(rate: u32, freq: f32) -> impl Fn(u32) -> f32 {
    move |i| (i as f32 / rate as f32 * freq * std::f32::consts::TAU).sin() * 0.5
}

fn fake(capture: Option<Capture>, skew: f64) -> DeviceChoice {
    DeviceChoice::Fake {
        rate: RATE,
        latency: LATENCY,
        period: Duration::from_millis(10),
        skew,
        capture,
        unplugged: Arc::default(),
    }
}

struct Files {
    dir: tempfile::TempDir,
}

impl Files {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }
    fn wav(&self, name: &str, rate: u32, secs: f64, f: impl Fn(u32) -> f32) -> PathBuf {
        let p = self.dir.path().join(name);
        write_wav(&p, rate, (secs * rate as f64) as u32, f);
        p
    }
}

/// Cheamă `tick` (ca actorul) cât așteptăm.
fn run_for(out: &mut NativeOutput, d: Duration) {
    let end = Instant::now() + d;
    while Instant::now() < end {
        out.tick();
        sleep(Duration::from_millis(5));
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

#[test]
fn pozitia_urmeaza_timpul_real_minus_latenta() {
    let f = Files::new();
    let p = f.wav("a.wav", RATE, 5.0, sine(RATE, 440.0));
    let mut out = NativeOutput::open(fake(None, 1.0)).unwrap();
    let duration = out.load(&p, false).unwrap().unwrap();
    assert!((duration.as_secs_f64() - 5.0).abs() < 0.01);
    let start = Instant::now();
    run_for(&mut out, Duration::from_millis(200));
    // La pornire placa poate cere date înainte de primul bloc decodat;
    // de aici încolo ring-ul nu are voie să se golească.
    let underruns_at_start = out.stats().underruns;
    run_for(&mut out, Duration::from_millis(1_300));
    let elapsed = start.elapsed();
    let pos = out.position();
    // Ce se aude = ce s-a dat plăcii minus latența ei (20 ms).
    let expected = ms(elapsed) - ms(LATENCY);
    assert!(
        (ms(pos) - expected).abs() < 30.0,
        "poziție {:.1} ms, așteptat ~{expected:.1}",
        ms(pos)
    );
    assert_eq!(
        out.stats().underruns,
        underruns_at_start,
        "ring-ul nu s-a golit în redare"
    );
    assert_eq!(out.output_latency(), LATENCY);
}

#[test]
fn resampling_44100_la_48000_pastreaza_durata() {
    let f = Files::new();
    let p = f.wav("cd.wav", 44_100, 1.0, sine(44_100, 1_000.0));
    let mut out = NativeOutput::open(fake(None, 1.0)).unwrap();
    out.load(&p, false).unwrap();
    let t = Instant::now();
    while !out.is_finished() && t.elapsed() < Duration::from_secs(3) {
        run_for(&mut out, Duration::from_millis(20));
    }
    assert!(out.is_finished(), "piesa s-a terminat");
    let stats = out.stats();
    let frames = stats.consumed - stats.current_start.unwrap();
    // 1 s la 44,1 kHz = exact 48.000 cadre la 48 kHz (±2 din filtru).
    assert!(frames.abs_diff(48_000) <= 2, "{frames} cadre");
    // Când ultimul cadru a plecat spre placă, se aude încă cu „latența" în urmă.
    let pos = out.position().as_secs_f64();
    let expected = 1.0 - LATENCY.as_secs_f64();
    assert!((pos - expected).abs() < 0.002, "poziția la final: {pos}");
}

#[test]
fn seek_precis_si_fara_pocnitura() {
    let f = Files::new();
    // Semnal constant: orice salt brusc de nivel s-ar vedea ca „pocnitură".
    let p = f.wav("dc.wav", RATE, 6.0, |_| 0.5);
    let cap: Capture = Arc::new(Mutex::new(Vec::new()));
    let mut out = NativeOutput::open(fake(Some(cap.clone()), 1.0)).unwrap();
    out.load(&p, false).unwrap();
    run_for(&mut out, Duration::from_millis(500));
    out.seek(Duration::from_secs(3)).unwrap();
    assert_eq!(
        out.position(),
        Duration::from_secs(3),
        "poziția cerută imediat"
    );
    let t = Instant::now();
    run_for(&mut out, Duration::from_millis(500));
    let pos = out.position().as_secs_f64();
    let expected = 3.0 + t.elapsed().as_secs_f64() - LATENCY.as_secs_f64();
    assert!(
        (pos - expected).abs() < 0.04,
        "după seek: {pos:.3} s, așteptat ~{expected:.3}"
    );

    // Între două eșantioane consecutive, nivelul nu sare (rampă de 5 ms).
    let samples = cap.lock().unwrap().clone();
    let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
    let max_jump = left
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    assert!(max_jump < 0.01, "salt maxim între eșantioane: {max_jump}");
    // Și a existat o tăietură (volumul a coborât la 0 la seek).
    assert!(left.iter().skip(4_800).any(|x| x.abs() < 1e-4));
}

#[test]
fn pauza_si_play_cu_rampa_si_pozitie_pe_loc() {
    let f = Files::new();
    let p = f.wav("dc.wav", RATE, 5.0, |_| 0.5);
    let cap: Capture = Arc::new(Mutex::new(Vec::new()));
    let mut out = NativeOutput::open(fake(Some(cap.clone()), 1.0)).unwrap();
    out.load(&p, false).unwrap();
    run_for(&mut out, Duration::from_millis(400));
    out.pause();
    run_for(&mut out, Duration::from_millis(100));
    let paused_at = out.position();
    run_for(&mut out, Duration::from_millis(300));
    assert_eq!(out.position(), paused_at, "în pauză poziția stă");
    out.resume();
    run_for(&mut out, Duration::from_millis(300));
    assert!(out.position() > paused_at);

    let samples = cap.lock().unwrap().clone();
    let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
    let max_jump = left
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    assert!(max_jump < 0.01, "fără pocnituri la pauză/play: {max_jump}");
}

#[test]
fn gapless_fara_esantioane_lipsa_intre_piese() {
    let f = Files::new();
    // A = +0,4 constant, B = −0,4 constant, exact 1 s fiecare.
    let a = f.wav("a.wav", RATE, 1.0, |_| 0.4);
    let b = f.wav("b.wav", RATE, 1.0, |_| -0.4);
    let cap: Capture = Arc::new(Mutex::new(Vec::new()));
    let mut out = NativeOutput::open(fake(Some(cap.clone()), 1.0)).unwrap();
    out.set_gapless(true);
    out.load(&a, false).unwrap();
    out.preload(&b);
    let t = Instant::now();
    while !out.is_finished() && t.elapsed() < Duration::from_secs(3) {
        run_for(&mut out, Duration::from_millis(10));
    }
    let flush_before = out.stats().flush_to;
    // Ca actorul: la final de piesă cere următoarea; motorul o adoptă (fără flush).
    out.load(&b, false).unwrap();
    assert_eq!(
        out.stats().flush_to,
        flush_before,
        "piesa B nu a fost reîncărcată"
    );
    assert_eq!(
        out.stats().current_start,
        Some(48_000),
        "B începe exact după ultimul cadru din A"
    );
    let underruns = out.stats().underruns;
    run_for(&mut out, Duration::from_millis(1_300));
    assert!(out.is_finished());
    assert_eq!(
        out.stats().underruns,
        underruns,
        "niciun gol la trecerea A → B"
    );

    // În ce s-a auzit: A, apoi imediat B, fără liniște între ele.
    let samples = cap.lock().unwrap().clone();
    let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
    let first_a = left.iter().position(|x| *x > 0.3).unwrap();
    let last_b = left.iter().rposition(|x| *x < -0.3).unwrap();
    let span = last_b - first_a + 1;
    assert!(
        span.abs_diff(96_000) <= 300,
        "A + B = {span} cadre (așteptat ~96.000)"
    );
    let between = &left[first_a..=last_b];
    let longest_silence = between
        .split(|x| x.abs() > 0.05)
        .map(|run| run.len())
        .max()
        .unwrap_or(0);
    assert!(
        longest_silence <= 2,
        "liniște între piese: {longest_silence} cadre"
    );
}

#[test]
fn viteza_variabila_schimba_ritmul_pozitiei() {
    let f = Files::new();
    let p = f.wav("lung.wav", RATE, 8.0, sine(RATE, 440.0));
    let mut out = NativeOutput::open(fake(None, 1.0)).unwrap();
    out.load(&p, false).unwrap();
    run_for(&mut out, Duration::from_millis(500));
    out.set_speed(1.02);
    // Lăsăm noua viteză să treacă de ring-ul decodat în avans (~0,5 s).
    run_for(&mut out, Duration::from_millis(800));
    let (p1, t1) = (out.position(), Instant::now());
    run_for(&mut out, Duration::from_millis(2_000));
    let (p2, t2) = (out.position(), Instant::now());
    let speed = (p2 - p1).as_secs_f64() / (t2 - t1).as_secs_f64();
    assert!((speed - 1.02).abs() < 0.006, "viteza măsurată {speed:.4}");
}

#[test]
fn clicul_de_calibrare_se_aude_la_momentul_cerut_chiar_in_pauza() {
    let cap: Capture = Arc::new(Mutex::new(Vec::new()));
    let mut out = NativeOutput::open(fake(Some(cap.clone()), 1.0)).unwrap();
    let start_len = cap.lock().unwrap().len() / 2;
    out.play_click(Duration::from_millis(300));
    run_for(&mut out, Duration::from_millis(600));
    let samples = cap.lock().unwrap().clone();
    let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
    let onset = left[start_len..]
        .iter()
        .position(|x| x.abs() > 0.01)
        .expect("clicul s-a redat");
    // Cadrul la care a plecat spre placă + latența = momentul în care se aude.
    let heard_ms = onset as f64 / RATE as f64 * 1000.0 + ms(LATENCY);
    assert!(
        (heard_ms - 300.0).abs() < 25.0,
        "clic auzit la {heard_ms:.1} ms"
    );
}

#[test]
fn actorul_cu_motorul_nou_corecteaza_o_placa_prea_rapida() {
    use natrix_audio::{AudioEvent, Command, DriftConfig, QueueItem, Scheduled, spawn};
    use natrix_core::TrackId;

    let f = Files::new();
    let p = f.wav("lung.wav", RATE, 20.0, sine(RATE, 330.0));
    // Placa de sunet consumă cu 0,3% mai repede decât timpul real (plăcile
    // reale diferă cu ~0,005%; aici exagerăm ca testul să fie scurt).
    // Fără corecție, playerul ar fugi înainte cu 3 ms pe secundă. Pragul de
    // pornire e coborât la 6 ms doar aici, ca să vedem corecția în 9 s.
    let (h, rx, _t) = spawn(move || NativeOutput::open(fake(None, 1.003)));
    h.send(Command::SetDriftConfig(DriftConfig {
        dead_zone_ms: 6.0,
        settle_ms: 2.0,
        ..DriftConfig::default()
    }));
    h.send(Command::Schedule(Scheduled {
        item: QueueItem {
            id: TrackId::from_content(b"lung"),
            path: p,
        },
        position_ms: 0,
        at: Instant::now() + Duration::from_millis(100),
        paused: false,
    }));
    let mut reports = vec![];
    let end = Instant::now() + Duration::from_secs(9);
    while Instant::now() < end {
        if let Ok(AudioEvent::Sync(r)) = rx.recv_timeout(Duration::from_millis(100)) {
            reports.push(r);
        }
    }
    assert!(reports.len() > 10);
    assert!(
        reports.iter().any(|r| r.rate < 1.0),
        "a încetinit ca să compenseze placa prea rapidă"
    );
    // Converge: după prima corecție, drift-ul revine aproape de zero...
    let first_fix = reports.iter().position(|r| r.rate < 1.0).unwrap();
    let after: Vec<f64> = reports[first_fix..]
        .iter()
        .map(|r| r.drift_ms.abs())
        .collect();
    let best = after.iter().cloned().fold(f64::MAX, f64::min);
    let worst = reports.iter().map(|r| r.drift_ms.abs()).fold(0.0, f64::max);
    eprintln!(
        "drift: max {worst:.1} ms, minim după corecție {best:.1} ms; viteze: {:?}",
        reports
            .iter()
            .map(|r| (r.rate * 1000.0).round() / 1000.0)
            .collect::<Vec<_>>()
    );
    // (Controlerul e proporțional: la 0,3% abatere, echilibrul e la
    // 0,003 × 2000 ms = 6 ms; la 50 ppm reali ar fi 0,1 ms.)
    assert!(
        best < 8.0,
        "corecția aduce drift-ul înapoi: minim {best:.1} ms"
    );
    // ...și nu scapă niciodată de sub control.
    assert!(worst < 15.0, "drift maxim {worst:.1} ms");
    assert!(reports.iter().all(|r| !r.seeked), "fără seek-uri");
    assert!(
        reports
            .iter()
            .all(|r| (r.output_latency_ms - 20.0).abs() < 0.5),
        "latența raportată de dispozitiv apare în raport"
    );
}

#[test]
fn castile_scoase_si_puse_la_loc_redarea_continua() {
    let f = Files::new();
    let p = f.wav("a.wav", RATE, 10.0, sine(RATE, 440.0));
    let unplugged = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let choice = DeviceChoice::Fake {
        rate: RATE,
        latency: LATENCY,
        period: Duration::from_millis(10),
        skew: 1.0,
        capture: None,
        unplugged: unplugged.clone(),
    };
    let mut out = NativeOutput::open(choice).unwrap();
    out.set_volume(0.5);
    out.load(&p, false).unwrap();
    run_for(&mut out, Duration::from_millis(1_000));
    let before = out.position();
    assert!(ms(before) > 800.0);

    unplugged.store(true, std::sync::atomic::Ordering::Relaxed);
    run_for(&mut out, Duration::from_millis(1_500));
    let stuck = ms(out.position());
    assert!(stuck - ms(before) < 100.0, "fără placă, poziția stă pe loc");

    unplugged.store(false, std::sync::atomic::Ordering::Relaxed);
    run_for(&mut out, Duration::from_millis(2_000));
    let after = ms(out.position());
    assert!(
        after > stuck + 700.0 && after < stuck + 2_050.0,
        "a continuat de unde a rămas: {stuck:.0} → {after:.0} ms"
    );
}
