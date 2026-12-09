//! Asistentul de calibrare a latenței de ieșire.
//!
//! Căștile Bluetooth (și unele plăci de sunet) întârzie sunetul cu 100–300
//! ms. Ca să aflăm cât, aplicația redă un metronom, iar utilizatorul apasă
//! o tastă pe fiecare „clic" auzit. Diferența dintre momentul în care
//! clicul a PLECAT spre placa de sunet și momentul apăsării ≈ cât durează
//! până ajunge sunetul la urechi.
//!
//! Detalii care contează:
//! - primele bătăi le ignorăm (omul „prinde" ritmul abia după câteva);
//! - folosim MEDIANA, nu media: o apăsare ratată nu strică rezultatul;
//! - oamenii tind să apese puțin ÎNAINTEA bătăii când țin ritmul
//!   (~20–40 ms). Pe căști cu fir asta compensează aproximativ latența
//!   lor mică, deci rezultatul e ~0; pe Bluetooth rezultatul arată exact
//!   întârzierea în plus. De aceea e o estimare cu ±20 ms, nu o măsurătoare.

/// Rezultatul calibrării.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LatencyEstimate {
    /// Latența sugerată (ms): mediana întârzierii apăsărilor.
    pub latency_ms: f64,
    /// Cât de împrăștiate au fost apăsările (abaterea absolută mediană, ms).
    /// Peste ~40 ms rezultatul e nesigur (merită repetat).
    pub spread_ms: f64,
    /// Câte apăsări au fost folosite.
    pub taps_used: usize,
}

/// Estimează latența din momentele bătăilor și ale apăsărilor (ms, pe
/// același ceas). `warmup` = câte bătăi de la început ignorăm.
/// Întoarce `None` dacă sunt prea puține apăsări utile (sub 5).
pub fn estimate_latency(
    beats_ms: &[f64],
    taps_ms: &[f64],
    warmup: usize,
) -> Option<LatencyEstimate> {
    if beats_ms.len() < 2 {
        return None;
    }
    let interval = beats_ms[1] - beats_ms[0];
    let counted = &beats_ms[warmup.min(beats_ms.len())..];
    // Fiecare apăsare e atribuită bătăii dinaintea ei (sunetul vine DUPĂ ce
    // pleacă bătaia), dar acceptăm și puțin înainte (apăsare anticipată).
    let mut delays: Vec<f64> = taps_ms
        .iter()
        .filter_map(|&tap| {
            counted
                .iter()
                .map(|&beat| tap - beat)
                .filter(|d| *d > -interval * 0.25 && *d < interval * 0.75)
                .min_by(|a, b| a.abs().total_cmp(&b.abs()))
        })
        .collect();
    if delays.len() < 5 {
        return None;
    }
    let latency = median(&mut delays);
    let mut deviations: Vec<f64> = delays.iter().map(|d| (d - latency).abs()).collect();
    Some(LatencyEstimate {
        latency_ms: latency,
        spread_ms: median(&mut deviations),
        taps_used: delays.len(),
    })
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn beats() -> Vec<f64> {
        (0..16).map(|i| 1_000.0 + i as f64 * 600.0).collect()
    }

    #[test]
    fn casti_bluetooth_de_200_ms() {
        let b = beats();
        // Apăsări la ~200 ms după fiecare bătaie, cu mici variații umane.
        let wobble = [
            -12.0, 8.0, 3.0, -5.0, 15.0, -9.0, 0.0, 6.0, -3.0, 11.0, -7.0, 2.0,
        ];
        let taps: Vec<f64> = b[4..]
            .iter()
            .zip(wobble)
            .map(|(beat, w)| beat + 200.0 + w)
            .collect();
        let e = estimate_latency(&b, &taps, 4).unwrap();
        assert!((e.latency_ms - 200.0).abs() < 5.0, "{e:?}");
        assert!(e.spread_ms < 10.0);
        assert_eq!(e.taps_used, 12);
    }

    #[test]
    fn apasarile_ratate_nu_strica_mediana() {
        let b = beats();
        let mut taps: Vec<f64> = b[4..].iter().map(|beat| beat + 150.0).collect();
        // Două apăsări aiurea și una lipsă.
        taps[2] += 250.0;
        taps[5] -= 120.0;
        taps.remove(8);
        let e = estimate_latency(&b, &taps, 4).unwrap();
        assert!((e.latency_ms - 150.0).abs() < 1.0, "{e:?}");
    }

    #[test]
    fn apasare_putin_inainte_pe_casti_cu_fir() {
        let b = beats();
        let taps: Vec<f64> = b[4..].iter().map(|beat| beat - 25.0).collect();
        let e = estimate_latency(&b, &taps, 4).unwrap();
        assert!((e.latency_ms + 25.0).abs() < 1.0, "{e:?}");
    }

    #[test]
    fn prea_putine_apasari() {
        let b = beats();
        let taps = [b[5] + 100.0, b[6] + 100.0, b[7] + 100.0];
        assert_eq!(estimate_latency(&b, &taps, 4), None);
        assert_eq!(estimate_latency(&b[..1], &taps, 0), None);
    }

    #[test]
    fn primele_batai_sunt_ignorate() {
        let b = beats();
        // La început omul e haotic (+400 ms), apoi stabil la 100 ms.
        let mut taps: Vec<f64> = b[..4].iter().map(|beat| beat + 400.0).collect();
        taps.extend(b[4..].iter().map(|beat| beat + 100.0));
        let e = estimate_latency(&b, &taps, 4).unwrap();
        assert!((e.latency_ms - 100.0).abs() < 1.0, "{e:?}");
    }
}
