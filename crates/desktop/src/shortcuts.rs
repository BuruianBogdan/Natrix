//! Scurtăturile globale: ce combinații acceptăm și cum detectăm conflictele.
//!
//! O scurtătură globală e „înghițită" de sistem: cât e înregistrată, tasta nu
//! mai ajunge la jocuri sau la alte programe. De aceea nu acceptăm taste de
//! scris fără modificator (un „V" global ar dispărea din orice chat).

use serde::de::Deserializer;
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::str::FromStr;

/// Ce poate face o scurtătură.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Microfonul e deschis cât ții tasta.
    PushToTalk,
    ToggleMute,
    ToggleDeafen,
    PlayPause,
    Skip,
    VolumeDown,
    VolumeUp,
}

impl Action {
    pub const ALL: [Action; 7] = [
        Action::PushToTalk,
        Action::ToggleMute,
        Action::ToggleDeafen,
        Action::PlayPause,
        Action::Skip,
        Action::VolumeDown,
        Action::VolumeUp,
    ];

    /// Numele din `settings.json` și din interfață (același ca la serde).
    pub fn key(self) -> &'static str {
        match self {
            Action::PushToTalk => "push_to_talk",
            Action::ToggleMute => "toggle_mute",
            Action::ToggleDeafen => "toggle_deafen",
            Action::PlayPause => "play_pause",
            Action::Skip => "skip",
            Action::VolumeDown => "volume_down",
            Action::VolumeUp => "volume_up",
        }
    }

    /// Numele afișat.
    pub fn label(self) -> &'static str {
        match self {
            Action::PushToTalk => "Push-to-talk",
            Action::ToggleMute => "Microfon pe mut",
            Action::ToggleDeafen => "Deafen",
            Action::PlayPause => "Play / pauză",
            Action::Skip => "Piesa următoare",
            Action::VolumeDown => "Volum muzică −",
            Action::VolumeUp => "Volum muzică +",
        }
    }

    /// Implicit: Ctrl+Shift+F6…F11, aproape nefolosite de jocuri și de alte
    /// programe. Push-to-talk n-are implicit: tasta bună depinde de joc.
    fn default_chord(self) -> Option<Chord> {
        let key = match self {
            Action::PushToTalk => return None,
            Action::ToggleMute => "F6",
            Action::ToggleDeafen => "F7",
            Action::PlayPause => "F8",
            Action::Skip => "F9",
            Action::VolumeDown => "F10",
            Action::VolumeUp => "F11",
        };
        Some(Chord {
            ctrl: true,
            shift: true,
            alt: false,
            meta: false,
            key: key.into(),
        })
    }
}

/// O combinație de taste. `key` e `KeyboardEvent.code` din browser („KeyV",
/// „F9"), adică poziția fizică: merge la fel pe orice aranjament.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Cmd pe macOS, Win pe Windows.
    pub meta: bool,
    pub key: String,
}

/// De ce nu acceptăm o combinație.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChordError {
    #[error("tasta asta nu poate fi folosită în scurtături")]
    Unsupported,
    #[error("adaugă Ctrl, Alt sau Cmd/Win: altfel n-ai mai putea scrie cu tasta asta nicăieri")]
    NeedsModifier,
    #[error("Ctrl+Alt e același lucru cu AltGr: ai bloca literele cu diacritice")]
    AltGr,
    #[error("combinația e folosită de sistem")]
    System,
    #[error("combinația e folosită deja de Natrix (ecranul de Debug)")]
    Natrix,
    #[error("e deja folosită pentru „{}”", .0.label())]
    Taken(Action),
}

/// Sistemul pe care rulăm (parametru, ca regulile să fie testate pe toate).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Mac,
    Other,
}

impl Os {
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Other
        }
    }
}

impl fmt::Display for Chord {
    /// Ordinea fixă face comparația între șiruri sigură.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [
            (self.ctrl, "Control+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
            (self.meta, "Super+"),
        ] {
            if on {
                f.write_str(name)?;
            }
        }
        f.write_str(&self.key)
    }
}

impl FromStr for Chord {
    type Err = ChordError;

    fn from_str(s: &str) -> Result<Self, ChordError> {
        let mut parts: Vec<&str> = s.split('+').map(str::trim).collect();
        let key = parts.pop().unwrap_or_default();
        if !is_supported(key) {
            return Err(ChordError::Unsupported);
        }
        let mut chord = Chord {
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
            key: key.into(),
        };
        for part in parts {
            match part {
                "Control" => chord.ctrl = true,
                "Alt" => chord.alt = true,
                "Shift" => chord.shift = true,
                "Super" => chord.meta = true,
                _ => return Err(ChordError::Unsupported),
            }
        }
        Ok(chord)
    }
}

/// F1–F24.
fn is_function(key: &str) -> bool {
    key.strip_prefix('F')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n))
}

/// Tastele care nu scriu nimic: se pot folosi și singure.
fn works_alone(key: &str) -> bool {
    is_function(key)
        || key.starts_with("Numpad")
        || matches!(key, "Insert" | "Pause" | "ScrollLock")
}

/// Tastele pe care le înțelege și pluginul de scurtături.
fn is_supported(key: &str) -> bool {
    let suffix_is = |prefix: &str, ok: fn(char) -> bool| {
        key.strip_prefix(prefix).is_some_and(|rest| {
            let mut chars = rest.chars();
            chars.next().is_some_and(ok) && chars.next().is_none()
        })
    };
    is_function(key)
        || suffix_is("Key", |c| c.is_ascii_uppercase())
        || suffix_is("Digit", |c| c.is_ascii_digit())
        || suffix_is("Numpad", |c| c.is_ascii_digit())
        || matches!(
            key,
            "NumpadAdd" | "NumpadSubtract" | "NumpadMultiply" | "NumpadDivide" | "NumpadDecimal"
        )
        || matches!(
            key,
            "Backquote"
                | "Backslash"
                | "BracketLeft"
                | "BracketRight"
                | "Comma"
                | "Equal"
                | "Minus"
                | "Period"
                | "Quote"
                | "Semicolon"
                | "Slash"
        )
        || matches!(
            key,
            "Space"
                | "Insert"
                | "Delete"
                | "Home"
                | "End"
                | "PageUp"
                | "PageDown"
                | "ArrowUp"
                | "ArrowDown"
                | "ArrowLeft"
                | "ArrowRight"
                | "Pause"
                | "ScrollLock"
        )
}

impl Chord {
    /// Regulile care nu țin de celelalte scurtături.
    pub fn check(&self, os: Os) -> Result<(), ChordError> {
        let text = self.to_string();
        if matches!(text.as_str(), "Control+Shift+KeyD" | "Shift+Super+KeyD") {
            return Err(ChordError::Natrix);
        }
        // Doar cele mai cunoscute; restul le semnalează sistemul la înregistrare.
        let system: &[&str] = match os {
            Os::Mac => &[
                "Super+KeyA",
                "Super+KeyC",
                "Super+KeyH",
                "Super+KeyM",
                "Super+KeyQ",
                "Super+KeyS",
                "Super+KeyV",
                "Super+KeyW",
                "Super+KeyX",
                "Super+KeyZ",
                "Super+Space",
                "Control+Space",
                "Shift+Super+KeyZ",
                "Shift+Super+Digit3",
                "Shift+Super+Digit4",
                "Shift+Super+Digit5",
                "Control+ArrowUp",
                "Control+ArrowDown",
                "Control+ArrowLeft",
                "Control+ArrowRight",
            ],
            Os::Other => &[
                "Alt+F4",
                "Alt+Space",
                "Control+KeyA",
                "Control+KeyC",
                "Control+KeyS",
                "Control+KeyV",
                "Control+KeyX",
                "Control+KeyZ",
                "Control+Alt+Delete",
                "Super+KeyL",
                "Super+KeyD",
                "Super+KeyE",
                "Super+KeyR",
                // Windows îl ține pentru depanator.
                "F12",
            ],
        };
        if system.contains(&text.as_str()) {
            return Err(ChordError::System);
        }
        if works_alone(&self.key) {
            return Ok(());
        }
        if !(self.ctrl || self.alt || self.meta) {
            return Err(ChordError::NeedsModifier);
        }
        if os == Os::Other && self.ctrl && self.alt && !self.meta {
            return Err(ChordError::AltGr);
        }
        Ok(())
    }
}

/// Toate scurtăturile; `None` = acțiunea nu are scurtătură.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcuts(BTreeMap<Action, Option<Chord>>);

impl Default for Shortcuts {
    fn default() -> Self {
        Self(Action::ALL.map(|a| (a, a.default_chord())).into())
    }
}

impl Shortcuts {
    pub fn get(&self, action: Action) -> Option<&Chord> {
        self.0.get(&action).and_then(Option::as_ref)
    }

    /// Schimbă scurtătura unei acțiuni, dacă e permisă și liberă.
    pub fn set(&mut self, action: Action, chord: Option<Chord>, os: Os) -> Result<(), ChordError> {
        if let Some(c) = &chord {
            c.check(os)?;
            if let Some(other) = self.owner(c).filter(|a| *a != action) {
                return Err(ChordError::Taken(other));
            }
        }
        self.0.insert(action, chord);
        Ok(())
    }

    fn owner(&self, chord: &Chord) -> Option<Action> {
        Action::ALL
            .into_iter()
            .find(|a| self.get(*a) == Some(chord))
    }

    /// Ce trebuie înregistrat în sistem.
    ///
    /// Sistemul cere potrivire EXACTĂ: cu push-to-talk pe F8, Shift+F8 nu s-ar
    /// declanșa. Dar în jocuri ții des Shift (alergat) sau Ctrl (ghemuit), deci
    /// pentru push-to-talk înregistrăm și aceste variante, dacă sunt libere.
    pub fn registrations(&self, os: Os) -> Vec<Registration> {
        let mut all: Vec<Registration> = Action::ALL
            .into_iter()
            .filter_map(|action| {
                Some(Registration {
                    action,
                    chord: self.get(action)?.clone(),
                    variant: false,
                })
            })
            .collect();
        if let Some(ptt) = self.get(Action::PushToTalk) {
            for (ctrl, shift) in [(false, true), (true, false), (true, true)] {
                let chord = Chord {
                    ctrl: ptt.ctrl || ctrl,
                    shift: ptt.shift || shift,
                    ..ptt.clone()
                };
                if chord.check(os).is_ok() && all.iter().all(|r| r.chord != chord) {
                    all.push(Registration {
                        action: Action::PushToTalk,
                        chord,
                        variant: true,
                    });
                }
            }
        }
        all
    }
}

/// O combinație de înregistrat și ce declanșează.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registration {
    pub action: Action,
    pub chord: Chord,
    /// Variantă automată (push-to-talk cu Shift/Ctrl ținut): dacă e ocupată,
    /// nu e o eroare de arătat.
    pub variant: bool,
}

impl Serialize for Shortcuts {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(Action::ALL.len()))?;
        for a in Action::ALL {
            map.serialize_entry(a.key(), &self.get(a).map(Chord::to_string))?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Shortcuts {
    /// Tolerantă: o intrare stricată revine la implicit. Altfel o singură
    /// greșeală în `settings.json` ar pierde toate setările (și identitatea).
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = HashMap::<String, Option<String>>::deserialize(d)?;
        let mut out = Self(Action::ALL.map(|a| (a, None)).into());
        let mut broken = Vec::new();
        for a in Action::ALL {
            let chord = match raw.get(a.key()) {
                Some(None) => continue,
                Some(Some(text)) => text.parse().ok(),
                None => None,
            };
            if chord.is_none_or(|c| out.set(a, Some(c), Os::current()).is_err()) {
                broken.push(a);
            }
        }
        // Implicitele vin la urmă, ca să nu ia locul unei alegeri a utilizatorului.
        for a in broken {
            let _ = out.set(a, a.default_chord(), Os::current());
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(s: &str) -> Chord {
        s.parse().unwrap()
    }

    #[test]
    fn citeste_si_scrie_in_aceeasi_forma() {
        assert_eq!(chord("Shift+Control+F9").to_string(), "Control+Shift+F9");
        assert_eq!(chord("Super+Alt+KeyM").to_string(), "Alt+Super+KeyM");
        for bad in [
            "",
            "Control+",
            "Control+Shift",
            "F25",
            "F0",
            "KeyĂ",
            "Keyab",
            "Control++F9",
            "MediaPlayPause",
            "Escape",
            "CapsLock",
        ] {
            assert_eq!(bad.parse::<Chord>(), Err(ChordError::Unsupported), "{bad}");
        }
    }

    #[test]
    fn tastele_de_scris_cer_modificator() {
        for os in [Os::Mac, Os::Other] {
            for bad in ["KeyV", "Shift+KeyV", "Space", "ArrowUp"] {
                assert_eq!(
                    chord(bad).check(os),
                    Err(ChordError::NeedsModifier),
                    "{bad}"
                );
            }
            for ok in [
                "F8",
                "Shift+F8",
                "Numpad0",
                "Insert",
                "Alt+KeyV",
                "Control+Shift+KeyM",
            ] {
                assert_eq!(chord(ok).check(os), Ok(()), "{ok}");
            }
        }
    }

    #[test]
    fn combinatiile_sistemului_sunt_refuzate() {
        assert_eq!(chord("Super+KeyQ").check(Os::Mac), Err(ChordError::System));
        assert_eq!(chord("Alt+F4").check(Os::Other), Err(ChordError::System));
        assert_eq!(chord("Alt+F4").check(Os::Mac), Ok(()));
        assert_eq!(chord("F12").check(Os::Other), Err(ChordError::System));
        assert_eq!(
            chord("Control+Shift+KeyD").check(Os::Mac),
            Err(ChordError::Natrix)
        );
        // AltGr+S = „ș" pe tastatura românească.
        assert_eq!(
            chord("Control+Alt+KeyS").check(Os::Other),
            Err(ChordError::AltGr)
        );
        assert_eq!(chord("Control+Alt+KeyS").check(Os::Mac), Ok(()));
    }

    #[test]
    fn detecteaza_conflictele_intre_actiuni() {
        let mut s = Shortcuts::default();
        let skip = s.get(Action::Skip).cloned();
        assert_eq!(
            s.set(Action::ToggleMute, skip.clone(), Os::Mac),
            Err(ChordError::Taken(Action::Skip))
        );
        // Aceeași scurtătură pe aceeași acțiune nu e conflict.
        assert_eq!(s.set(Action::Skip, skip.clone(), Os::Mac), Ok(()));
        // După ce o eliberăm, se poate folosi.
        s.set(Action::Skip, None, Os::Mac).unwrap();
        assert_eq!(s.set(Action::ToggleMute, skip.clone(), Os::Mac), Ok(()));
        assert_eq!(s.get(Action::ToggleMute), skip.as_ref());
    }

    #[test]
    fn implicitele_sunt_valide_si_fara_conflicte() {
        for os in [Os::Mac, Os::Other] {
            let mut s = Shortcuts::default();
            for a in Action::ALL {
                let c = s.get(a).cloned();
                assert_eq!(s.set(a, c, os), Ok(()), "{a:?}");
            }
        }
    }

    #[test]
    fn push_to_talk_merge_si_cu_shift_sau_ctrl_tinut() {
        let mut s = Shortcuts::default();
        s.set(Action::PushToTalk, Some(chord("F9")), Os::Mac)
            .unwrap();
        let ptt: Vec<String> = s
            .registrations(Os::Mac)
            .iter()
            .filter(|r| r.action == Action::PushToTalk)
            .map(|r| r.chord.to_string())
            .collect();
        // Ctrl+Shift+F9 e deja „piesa următoare": rămâne a ei.
        assert_eq!(ptt, ["F9", "Shift+F9", "Control+F9"]);
        let skip: Vec<_> = s
            .registrations(Os::Mac)
            .into_iter()
            .filter(|r| r.chord == chord("Control+Shift+F9"))
            .collect();
        assert_eq!(skip.len(), 1);
        assert_eq!(skip[0].action, Action::Skip);
    }

    #[test]
    fn setarile_se_pastreaza_si_tolereaza_greseli() {
        let mut s = Shortcuts::default();
        s.set(Action::PushToTalk, Some(chord("F8")), Os::Mac)
            .unwrap();
        s.set(Action::Skip, None, Os::Mac).unwrap();
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Shortcuts>(&json).unwrap(), s);

        // Intrare stricată, acțiune necunoscută, duplicat: restul supraviețuiește.
        let s: Shortcuts = serde_json::from_str(
            r#"{"toggle_mute":"gunoi","altceva":"F1","skip":"F7","toggle_deafen":"F7","play_pause":null}"#,
        )
        .unwrap();
        assert_eq!(s.get(Action::ToggleMute), Some(&chord("Control+Shift+F6")));
        assert_eq!(s.get(Action::ToggleDeafen), Some(&chord("F7")));
        assert_eq!(s.get(Action::Skip), Some(&chord("Control+Shift+F9")));
        assert_eq!(s.get(Action::PlayPause), None);
    }
}
