//! Rețele simulate, în timp virtual: pierderi, reordonare, jitter, blocaje.

use super::*;

/// Generator pseudo-aleator determinist (xorshift).
struct Rng(u64);

impl Rng {
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Payload-ul conține numărul cadrului, ca să verificăm ordinea.
fn payload(n: u32) -> [u8; 4] {
    n.to_be_bytes()
}

fn number(p: &[u8]) -> u32 {
    u32::from_be_bytes(p.try_into().unwrap())
}

struct Report {
    out: Vec<Playout>,
    stats: JitterStats,
    target: f64,
}

/// Trimite `frames` cadre; `net(n, rng)` = întârzierea în ms, `None` = pierdut.
fn simulate(frames: u32, mut net: impl FnMut(u32, &mut Rng) -> Option<f64>) -> Report {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut arrivals: Vec<(f64, u32)> = (0..frames)
        .filter_map(|n| net(n, &mut rng).map(|d| (f64::from(n) * 20.0 + d, n)))
        .collect();
    arrivals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut jb = JitterBuffer::default();
    let mut out = vec![];
    let mut next = arrivals.into_iter().peekable();
    for tick in 0..frames + 20 {
        let now = f64::from(tick) * 20.0 + 7.0;
        while let Some((at, n)) = next.next_if(|(at, _)| *at <= now) {
            jb.push(n as u16, n.wrapping_mul(960), &payload(n), at);
        }
        out.push(jb.pop(now));
    }
    Report {
        out,
        stats: jb.stats(),
        target: jb.target_ms(),
    }
}

fn played(r: &Report) -> Vec<u32> {
    r.out
        .iter()
        .filter_map(|p| match p {
            Playout::Packet(p) => Some(number(p)),
            _ => None,
        })
        .collect()
}

#[test]
fn retea_perfecta_reda_tot_in_ordine_cu_intarziere_minima() {
    let r = simulate(200, |_, _| Some(30.0));
    assert_eq!(played(&r), (0..200).collect::<Vec<_>>());
    assert_eq!(r.target, 40.0, "fără jitter, rezerva rămâne la minim");
    // Primul cadru: 30 ms rețea + cel mult 40 ms rezervă (+ un tact).
    let first = r
        .out
        .iter()
        .position(|p| matches!(p, Playout::Packet(_)))
        .unwrap();
    assert!(first <= 4, "a început la tactul {first}");
}

#[test]
fn pachetele_reordonate_se_redau_in_ordine() {
    // Fiecare al cincilea pachet întârzie 25 ms: ajunge după următorul.
    let r = simulate(200, |n, _| Some(if n % 5 == 0 { 45.0 } else { 20.0 }));
    assert_eq!(played(&r), (0..200).collect::<Vec<_>>());
    assert_eq!(r.stats.late, 0);
}

#[test]
fn pierderile_izolate_se_refac_din_fec() {
    let r = simulate(200, |n, _| (n % 10 != 5).then_some(20.0));
    let fec: Vec<u32> = r
        .out
        .iter()
        .filter_map(|p| match p {
            Playout::Fec(next) => Some(number(next) - 1),
            _ => None,
        })
        .collect();
    let lost: Vec<u32> = (0..200).filter(|n| n % 10 == 5).collect();
    assert_eq!(fec, lost, "fiecare cadru pierdut e refăcut din următorul");
    assert_eq!(r.stats.concealed, 0);
    assert_eq!(played(&r).len() + fec.len(), 200, "niciun cadru în minus");
}

#[test]
fn doua_pierderi_la_rand_plc_apoi_fec() {
    let r = simulate(60, |n, _| (n != 30 && n != 31).then_some(20.0));
    let i = r
        .out
        .iter()
        .position(|p| matches!(p, Playout::Packet(p) if number(p) == 29))
        .unwrap();
    assert_eq!(r.out[i + 1], Playout::Conceal);
    assert!(matches!(&r.out[i + 2], Playout::Fec(p) if number(p) == 32));
    assert!(matches!(&r.out[i + 3], Playout::Packet(p) if number(p) == 32));
}

#[test]
fn rezerva_creste_cu_jitterul_si_ramane_in_limite() {
    let calm = simulate(500, |_, r| Some(20.0 + r.unit() * 5.0));
    let wild = simulate(500, |_, r| Some(20.0 + r.unit() * 70.0));
    let awful = simulate(500, |_, r| Some(20.0 + r.unit() * 400.0));
    assert_eq!(calm.target, 40.0);
    assert!((70.0..=100.0).contains(&wild.target), "{}", wild.target);
    assert_eq!(awful.target, 120.0, "niciodată peste 120 ms");
}

#[test]
fn retea_proasta_aproape_tot_se_aude() {
    // 5% pierderi + jitter 0–50 ms (cu reordonare).
    let r = simulate(3_000, |_, r| {
        let delay = 30.0 + r.unit() * 50.0;
        (r.unit() >= 0.05).then_some(delay)
    });
    let order = played(&r);
    assert!(order.windows(2).all(|w| w[0] < w[1]), "mereu în ordine");
    let good = order.len() as u64 + r.stats.recovered;
    let percent = good as f64 / 30.0;
    eprintln!(
        "5% pierderi, jitter 50 ms: {percent:.1}% din cadre redate sau refăcute, \
         rezervă {:.0} ms, {:?}",
        r.target, r.stats
    );
    assert!(percent > 98.0, "{percent:.1}%");
}

#[test]
fn pauza_in_vorbire_nu_e_pierdere() {
    let mut jb = JitterBuffer::default();
    let mut out = vec![];
    // 10 cadre, 1 s de tăcere (secvența continuă, timestamp-ul sare), 10 cadre.
    let sent: Vec<(u16, u32)> = (0..10u16)
        .map(|n| (n, u32::from(n)))
        .chain((10..20u16).map(|n| (n, u32::from(n) + 50)))
        .collect();
    let mut next = sent.into_iter().peekable();
    for tick in 0..90u32 {
        let now = f64::from(tick) * 20.0;
        while let Some((seq, slot)) = next.next_if(|(_, slot)| *slot <= tick) {
            jb.push(seq, slot * 960, &payload(u32::from(seq)), now);
        }
        out.push(jb.pop(now));
    }
    let packets = out
        .iter()
        .filter(|p| matches!(p, Playout::Packet(_)))
        .count();
    assert_eq!(packets, 20);
    assert!(!out.iter().any(|p| matches!(p, Playout::Fec(_))));
    assert_eq!(jb.stats().concealed, 0, "pauza nu se numără ca pierdere");
    assert!(jb.is_idle());
}

#[test]
fn dupa_un_blocaj_intarzierea_revine() {
    // Rețeaua îngheață 600 ms la cadrul 100, apoi livrează totul deodată.
    let mut jb = JitterBuffer::default();
    for tick in 0..400u32 {
        let now = f64::from(tick) * 20.0;
        let frozen = (100..130).contains(&tick);
        if !frozen {
            let from = if tick == 130 { 100 } else { tick };
            for n in from..=tick {
                jb.push(n as u16, n * 960, &payload(n), now);
            }
        }
        jb.pop(now);
    }
    assert!(jb.stats().skipped > 0);
    assert!(
        jb.depth_ms() <= jb.target_ms() + 40.0,
        "rezervă {} ms la țintă {}",
        jb.depth_ms(),
        jb.target_ms()
    );
}

#[test]
fn contoarele_se_rotesc_fara_probleme() {
    let mut jb = JitterBuffer::default();
    let mut got = vec![];
    for tick in 0..100u32 {
        let now = f64::from(tick) * 20.0;
        let seq = 65_500u16.wrapping_add(tick as u16);
        let ts = (u32::MAX - 40 * 960).wrapping_add(tick * 960);
        jb.push(seq, ts, &payload(tick), now);
        if let Playout::Packet(p) = jb.pop(now) {
            got.push(number(&p));
        }
    }
    assert!(got.len() >= 97);
    assert!(got.windows(2).all(|w| w[1] == w[0] + 1));
}

#[test]
fn duplicatele_si_intarziatele_sunt_ignorate() {
    let mut jb = JitterBuffer::default();
    for n in 0..5u16 {
        jb.push(n, u32::from(n) * 960, &payload(n.into()), 0.0);
        jb.push(n, u32::from(n) * 960, &payload(n.into()), 0.0);
    }
    for tick in 0..3 {
        assert!(matches!(jb.pop(f64::from(tick) * 20.0), Playout::Packet(_)));
    }
    jb.push(0, 0, &payload(0), 60.0);
    assert_eq!(jb.stats().late, 1);
    assert!(matches!(jb.pop(60.0), Playout::Packet(p) if number(&p) == 3));
}
