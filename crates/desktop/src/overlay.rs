//! Setările overlay-ului și calculul locului lui pe ecran.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    /// Și pentru valori necunoscute: fișierul de setări nu trebuie să pice.
    #[serde(other)]
    TopCenter,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlaySettings {
    pub enabled: bool,
    pub corner: Corner,
    /// 1 = normal.
    pub scale: f64,
    /// 0–1.
    pub opacity: f64,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            corner: Corner::default(),
            scale: 1.0,
            opacity: 0.85,
        }
    }
}

impl OverlaySettings {
    /// Aduce valorile în limite (nu poți ajunge la un overlay invizibil).
    pub fn clamped(mut self) -> Self {
        let clamp = |v: f64, min, max, default| {
            if v.is_finite() {
                v.clamp(min, max)
            } else {
                default
            }
        };
        self.scale = clamp(self.scale, 0.75, 2.0, 1.0);
        self.opacity = clamp(self.opacity, 0.2, 1.0, 0.85);
        self
    }
}

/// Un dreptunghi pe ecran, în pixeli fizici.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Mărimea ferestrei la scara 1, în pixeli logici. Conținutul e de obicei mai
/// mic; restul e transparent și lasă click-urile să treacă.
const WIDTH: f64 = 280.0;
const HEIGHT: f64 = 260.0;
const MARGIN: f64 = 16.0;

/// Unde stă overlay-ul pe monitorul dat. `dpi` = pixeli fizici per pixel logic.
pub fn place(monitor: Rect, dpi: f64, s: &OverlaySettings) -> Rect {
    let px = |logical: f64| (logical * dpi).round();
    let width = px(WIDTH * s.scale).min(monitor.width as f64);
    let height = px(HEIGHT * s.scale).min(monitor.height as f64);
    let free_x = monitor.width as f64 - width;
    let free_y = monitor.height as f64 - height;
    let (margin_x, margin_y) = (px(MARGIN).min(free_x), px(MARGIN).min(free_y));
    let x = match s.corner {
        Corner::TopLeft | Corner::BottomLeft => margin_x,
        Corner::TopRight | Corner::BottomRight => free_x - margin_x,
        Corner::TopCenter => free_x / 2.0,
    };
    let y = match s.corner {
        Corner::TopLeft | Corner::TopRight | Corner::TopCenter => margin_y,
        Corner::BottomLeft | Corner::BottomRight => free_y - margin_y,
    };
    Rect {
        x: monitor.x + x.round() as i32,
        y: monitor.y + y.round() as i32,
        width: width as u32,
        height: height as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_HD: Rect = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };

    fn at(corner: Corner) -> OverlaySettings {
        OverlaySettings {
            corner,
            ..Default::default()
        }
    }

    #[test]
    fn colturile() {
        let r = place(FULL_HD, 1.0, &at(Corner::TopLeft));
        assert_eq!((r.x, r.y, r.width, r.height), (16, 16, 280, 260));
        let r = place(FULL_HD, 1.0, &at(Corner::BottomRight));
        assert_eq!((r.x, r.y), (1920 - 280 - 16, 1080 - 260 - 16));
        assert_eq!(place(FULL_HD, 1.0, &at(Corner::TopCenter)).x, 820);
    }

    #[test]
    fn al_doilea_monitor_si_ecran_retina() {
        let m = Rect {
            x: -2560,
            y: 200,
            width: 2560,
            height: 1440,
        };
        let r = place(m, 2.0, &at(Corner::TopRight));
        assert_eq!((r.x, r.y, r.width), (-32 - 560, 232, 560));
    }

    #[test]
    fn nu_iese_niciodata_de_pe_ecran() {
        let m = Rect {
            width: 300,
            height: 200,
            ..FULL_HD
        };
        for corner in [Corner::TopLeft, Corner::BottomRight, Corner::TopCenter] {
            let s = OverlaySettings {
                scale: 2.0,
                ..at(corner)
            };
            let r = place(m, 2.0, &s);
            assert!(r.x >= 0 && r.y >= 0, "{r:?}");
            assert!(r.x as u32 + r.width <= 300 && r.y as u32 + r.height <= 200);
        }
    }

    #[test]
    fn valorile_din_fisier_sunt_aduse_in_limite() {
        let s: OverlaySettings =
            serde_json::from_str(r#"{"scale":50,"opacity":0,"corner":"undeva"}"#).unwrap();
        let s = s.clamped();
        assert_eq!(
            (s.scale, s.opacity, s.corner),
            (2.0, 0.2, Corner::TopCenter)
        );
        assert!(!s.enabled);
    }
}
