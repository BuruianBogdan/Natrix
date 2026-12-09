//! Corecția de drift: ține playerul local pe poziția așteptată din ancoră.
//!
//! Chiar dacă toți pornesc în același moment, cu timpul se îndepărtează:
//! placa de sunet a fiecăruia bate puțin altfel (cristale diferite, 10–100
//! ppm), sistemul poate „sughița" sub sarcină, iar estimarea ceasului se
//! rafinează pe parcurs. Așa că, la fiecare ~500 ms, comparăm poziția REALĂ
//! a motorului audio cu poziția AȘTEPTATĂ din ancoră și corectăm în trepte:
//!
//! | diferență        | ce facem                                         |
//! |------------------|--------------------------------------------------|
//! | sub 30 ms        | nimic (nu se aude)                               |
//! | 30 – 500 ms      | ajustăm ușor viteza, până recuperăm              |
//! | peste 500 ms     | seek direct la poziția corectă                   |
//!
//! Viteza nu sare brusc: e proporțională cu diferența (recuperăm cam într-o
//! fereastră de `catch_up`), limitată la `max_rate_change`. Ca să nu
//! „oscileze" în jurul pragului, odată pornită, corecția continuă până când
//! diferența scade sub `settle` (histerezis), nu doar sub 30 ms.

use std::time::Duration;

/// Pragurile corecției (toate configurabile).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DriftConfig {
    /// Sub această diferență nu facem nimic (implicit 30 ms).
    pub dead_zone_ms: f64,
    /// Peste această diferență facem seek (implicit 500 ms).
    pub seek_threshold_ms: f64,
    /// Ajustarea maximă a vitezei, ca fracție (0.02 = ±2%). Peste ~2%
    /// schimbarea de tonalitate începe să se audă (vezi README / PR).
    pub max_rate_change: f64,
    /// În cât timp vrem să recuperăm diferența prin viteză.
    pub catch_up: Duration,
    /// O corecție de viteză pornită se oprește abia sub această diferență.
    pub settle_ms: f64,
}

impl Default for DriftConfig {
    fn default() -> Self {
        Self {
            dead_zone_ms: 30.0,
            seek_threshold_ms: 500.0,
            max_rate_change: 0.02,
            catch_up: Duration::from_secs(2),
            settle_ms: 8.0,
        }
    }
}

/// Ce trebuie să facă playerul.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Correction {
    /// Viteză normală, fără nimic de făcut.
    None,
    /// Redă cu această viteză (ex. 1.015 = cu 1,5% mai repede).
    Rate(f64),
    /// Sari la această poziție (ms) și revino la viteza normală.
    Seek(u64),
}

/// Controlerul: primește (poziție așteptată, poziție reală) și decide.
#[derive(Debug, Clone)]
pub struct DriftController {
    config: DriftConfig,
    /// `true` cât timp o corecție de viteză e în curs (pentru histerezis).
    correcting: bool,
}

impl DriftController {
    pub fn new(config: DriftConfig) -> Self {
        Self {
            config,
            correcting: false,
        }
    }

    pub fn config(&self) -> DriftConfig {
        self.config
    }

    pub fn set_config(&mut self, config: DriftConfig) {
        self.config = config;
    }

    /// Uită corecția în curs (după seek, pauză, piesă nouă).
    pub fn reset(&mut self) {
        self.correcting = false;
    }

    /// Decide corecția. `drift = așteptat − real`: pozitiv înseamnă că
    /// playerul e în urmă și trebuie să meargă mai repede.
    pub fn update(&mut self, expected_ms: f64, actual_ms: f64) -> Correction {
        let drift = expected_ms - actual_ms;
        let abs = drift.abs();
        let c = self.config;

        if abs > c.seek_threshold_ms {
            self.correcting = false;
            return Correction::Seek(expected_ms.max(0.0).round() as u64);
        }
        let threshold = if self.correcting {
            c.settle_ms
        } else {
            c.dead_zone_ms
        };
        if abs < threshold {
            self.correcting = false;
            return Correction::None;
        }
        self.correcting = true;
        // Proporțional: recuperăm `drift` în aproximativ `catch_up`.
        let change = (drift / (c.catch_up.as_secs_f64() * 1000.0))
            .clamp(-c.max_rate_change, c.max_rate_change);
        Correction::Rate(1.0 + change)
    }
}

impl Default for DriftController {
    fn default() -> Self {
        Self::new(DriftConfig::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diferenta_mica_nu_se_corecteaza() {
        let mut d = DriftController::default();
        assert_eq!(d.update(10_000.0, 10_000.0), Correction::None);
        assert_eq!(
            d.update(10_000.0, 9_975.0),
            Correction::None,
            "25 ms în urmă"
        );
        assert_eq!(
            d.update(10_000.0, 10_029.0),
            Correction::None,
            "29 ms înainte"
        );
    }

    #[test]
    fn diferenta_medie_ajusteaza_viteza_in_directia_buna() {
        let mut d = DriftController::default();
        // 40 ms în urmă: mai repede, proporțional (40 / 2000 = 2%).
        match d.update(10_000.0, 9_960.0) {
            Correction::Rate(r) => assert!((r - 1.02).abs() < 1e-9, "{r}"),
            other => panic!("{other:?}"),
        }
        d.reset();
        // 35 ms înainte: mai încet.
        match d.update(10_000.0, 10_035.0) {
            Correction::Rate(r) => assert!(r < 1.0 && r > 0.98, "{r}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn viteza_e_limitata() {
        let mut d = DriftController::default();
        // 400 ms în urmă ar cere 20%; limita e 2%.
        assert_eq!(d.update(10_000.0, 9_600.0), Correction::Rate(1.02));
        let mut d = DriftController::new(DriftConfig {
            max_rate_change: 0.05,
            ..DriftConfig::default()
        });
        assert_eq!(d.update(10_000.0, 9_600.0), Correction::Rate(1.05));
    }

    #[test]
    fn diferenta_mare_face_seek() {
        let mut d = DriftController::default();
        assert_eq!(d.update(60_000.0, 59_400.0), Correction::Seek(60_000));
        assert_eq!(d.update(60_000.0, 61_000.0), Correction::Seek(60_000));
    }

    #[test]
    fn histerezis_continua_pana_la_aproape_zero() {
        let mut d = DriftController::default();
        assert!(matches!(d.update(1_000.0, 960.0), Correction::Rate(_)));
        // 20 ms: sub pragul de pornire, dar corecția în curs continuă...
        assert!(matches!(d.update(1_000.0, 980.0), Correction::Rate(_)));
        // ...până sub 8 ms.
        assert_eq!(d.update(1_000.0, 995.0), Correction::None);
        // Și nu repornește la 20 ms.
        assert_eq!(d.update(1_000.0, 980.0), Correction::None);
    }

    #[test]
    fn simulare_player_care_merge_prea_incet_se_recupereaza() {
        // Placa de sunet merge cu 0,5% mai încet și a pornit cu 120 ms în urmă.
        let mut d = DriftController::default();
        let (mut expected, mut actual, mut rate) = (0.0, -120.0, 1.0);
        let skew = 0.995;
        let mut max_late = 0.0_f64;
        for step in 0..240 {
            // 500 ms de timp real
            expected += 500.0;
            actual += 500.0 * skew * rate;
            match d.update(expected, actual) {
                Correction::None => rate = 1.0,
                Correction::Rate(r) => rate = r,
                Correction::Seek(p) => {
                    actual = p as f64;
                    rate = 1.0;
                }
            }
            if step > 20 {
                max_late = max_late.max((expected - actual).abs());
            }
        }
        // După recuperare, diferența rămâne sub pragul de 30 ms.
        assert!(max_late < 30.0, "diferență maximă {max_late:.1} ms");
    }
}
