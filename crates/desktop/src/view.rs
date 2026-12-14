//! Ce arată tray-ul și overlay-ul, calculat dintr-o singură stare.

use crate::badge::Badge;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Track {
    pub title: String,
    pub artist: Option<String>,
}

/// Starea aplicației, atât cât contează în afara ferestrei principale.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot {
    /// Codul camerei și câți sunt în ea.
    pub room: Option<(String, usize)>,
    pub track: Option<Track>,
    pub playing: bool,
    pub in_voice: bool,
    pub muted: bool,
    pub deafened: bool,
    /// Se aude acum vocea mea.
    pub speaking: bool,
    /// Numele tuturor celor care vorbesc (inclusiv eu).
    pub speakers: Vec<String>,
}

/// Tray-ul, gata de afișat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayView {
    pub badge: Badge,
    pub tooltip: String,
    pub play_label: &'static str,
    /// Există ceva de pornit / oprit / sărit.
    pub can_play: bool,
    pub muted: bool,
    pub deafened: bool,
    pub room_label: String,
}

/// Ce desenează overlay-ul.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OverlayView {
    pub track: Option<Track>,
    pub speakers: Vec<String>,
    pub scale: f64,
    pub opacity: f64,
    /// Spre ce margine se aliniază conținutul.
    pub right: bool,
    pub bottom: bool,
    pub center: bool,
}

impl Snapshot {
    /// Microfonul e oprit, direct sau prin deafen.
    pub fn mic_off(&self) -> bool {
        self.muted || self.deafened
    }

    pub fn tray(&self) -> TrayView {
        let badge = if self.mic_off() {
            // Și în afara vocii: altfel ai intra pe mut fără să știi.
            Badge::Muted
        } else if self.in_voice && self.speaking {
            Badge::Speaking
        } else {
            Badge::None
        };
        let tooltip = match &self.track {
            Some(Track {
                title,
                artist: Some(artist),
            }) => format!("Natrix: {title} – {artist}"),
            Some(t) => format!("Natrix: {}", t.title),
            None => "Natrix".into(),
        };
        TrayView {
            badge,
            tooltip,
            play_label: if self.playing { "Pauză" } else { "Play" },
            can_play: self.track.is_some(),
            muted: self.mic_off(),
            deafened: self.deafened,
            room_label: match &self.room {
                Some((code, 1)) => format!("Camera {code} (doar tu)"),
                Some((code, n)) => format!("Camera {code} ({n} persoane)"),
                None => "Nu ești într-o cameră".into(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iconita_arata_vocea() {
        let mut s = Snapshot::default();
        assert_eq!(s.tray().badge, Badge::None);
        s.speaking = true;
        assert_eq!(s.tray().badge, Badge::None, "nu sunt în voce");
        s.in_voice = true;
        assert_eq!(s.tray().badge, Badge::Speaking);
        s.deafened = true;
        assert_eq!(s.tray().badge, Badge::Muted, "deafen oprește și microfonul");
        assert!(s.tray().muted && s.tray().deafened);
    }

    #[test]
    fn textele_din_meniu() {
        let mut s = Snapshot::default();
        let t = s.tray();
        assert_eq!((t.play_label, t.can_play), ("Play", false));
        assert_eq!(t.room_label, "Nu ești într-o cameră");
        s.room = Some(("K7MPQ2".into(), 3));
        s.playing = true;
        s.track = Some(Track {
            title: "Piesa".into(),
            artist: Some("Artist".into()),
        });
        let t = s.tray();
        assert_eq!((t.play_label, t.can_play), ("Pauză", true));
        assert_eq!(t.room_label, "Camera K7MPQ2 (3 persoane)");
        assert_eq!(t.tooltip, "Natrix: Piesa – Artist");
    }
}
