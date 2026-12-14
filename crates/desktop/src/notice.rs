//! Notificările discrete: ce spun și când merită arătate.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoticeSettings {
    pub member_joined: bool,
    pub missing_track: bool,
}

impl Default for NoticeSettings {
    fn default() -> Self {
        Self {
            member_joined: true,
            missing_track: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    Joined { name: String },
    Missing { title: String },
}

impl Notice {
    /// (titlu, text)
    pub fn text(&self) -> (String, String) {
        match self {
            Notice::Joined { name } => (
                format!("{name} a intrat în cameră"),
                "Ascultați împreună acum.".into(),
            ),
            Notice::Missing { title } => (
                "Piesa lipsește la tine".into(),
                format!("Nu ai „{title}” în bibliotecă: e liniște până la următoarea."),
            ),
        }
    }

    pub fn enabled(&self, s: &NoticeSettings) -> bool {
        match self {
            Notice::Joined { .. } => s.member_joined,
            Notice::Missing { .. } => s.missing_track,
        }
    }
}

/// Ține minte ce piesă lipsă am anunțat deja: starea camerei se repetă (pauză,
/// seek, reconectare), notificarea nu.
#[derive(Debug, Default)]
pub struct MissingWatch {
    announced: Option<String>,
}

impl MissingWatch {
    /// `current` = (ID-ul elementului din coadă, titlul) care se redă acum.
    pub fn update(&mut self, current: Option<(&str, &str)>, missing: &[String]) -> Option<Notice> {
        let (id, title) = current?;
        if self.announced.as_deref() == Some(id) || !missing.iter().any(|m| m == id) {
            return None;
        }
        self.announced = Some(id.into());
        Some(Notice::Missing {
            title: title.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn piesa_lipsa_se_anunta_o_singura_data() {
        let mut w = MissingWatch::default();
        let missing = vec!["b".to_string(), "c".to_string()];
        assert_eq!(w.update(None, &missing), None);
        assert_eq!(w.update(Some(("a", "A")), &missing), None);
        assert_eq!(
            w.update(Some(("b", "B")), &missing),
            Some(Notice::Missing { title: "B".into() })
        );
        assert_eq!(w.update(Some(("b", "B")), &missing), None, "pauză / seek");
        assert!(w.update(Some(("c", "C")), &missing).is_some());
    }

    #[test]
    fn fiecare_fel_se_poate_opri() {
        let s = NoticeSettings {
            member_joined: false,
            ..Default::default()
        };
        assert!(!Notice::Joined { name: "Ana".into() }.enabled(&s));
        assert!(Notice::Missing { title: "X".into() }.enabled(&s));
    }
}
