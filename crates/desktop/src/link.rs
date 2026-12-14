//! Linkurile `natrix://join/<cod>`.

use natrix_protocol::normalize_code;
use qrcodegen::{QrCode, QrCodeEcc};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    #[error("Linkul ăsta nu e o invitație Natrix.")]
    Unknown,
    #[error("Codul din link nu e bun. Cere prietenului linkul din nou.")]
    BadCode,
}

/// Linkul de invitație într-o cameră.
pub fn invite(code: &str) -> String {
    format!("natrix://join/{code}")
}

/// Un cod QR gata de desenat: latura în module și conturul pentru
/// `<path d="…">` (câte un pătrat de 1×1 pentru fiecare modul negru).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Qr {
    pub size: i32,
    pub path: String,
}

/// Codul QR al unui link. Corecția medie ajunge: îl citești de pe un ecran.
pub fn qr(text: &str) -> Option<Qr> {
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let size = code.size();
    let mut path = String::new();
    for y in 0..size {
        for x in (0..size).filter(|&x| code.get_module(x, y)) {
            path.push_str(&format!("M{x} {y}h1v1h-1z"));
        }
    }
    Some(Qr { size, path })
}

/// Codul camerei dintr-un link. Linkurile vin din afară (site-uri, chat), deci
/// acceptăm doar forma exactă; ce urmează după `?` sau `#` se ignoră.
pub fn parse(url: &str) -> Result<String, LinkError> {
    let (scheme, rest) = url.trim().split_once("://").ok_or(LinkError::Unknown)?;
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    let (action, code) = path.split_once('/').ok_or(LinkError::Unknown)?;
    if !scheme.eq_ignore_ascii_case("natrix") || !action.eq_ignore_ascii_case("join") {
        return Err(LinkError::Unknown);
    }
    // Unele programe adaugă singure „/" la sfârșit.
    let code = code.strip_suffix('/').unwrap_or(code);
    normalize_code(code).ok_or(LinkError::BadCode)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_bun() {
        for url in [
            "natrix://join/K7MPQ2",
            "natrix://join/k7mpq2",
            "NATRIX://JOIN/K7MPQ2/",
            " natrix://join/K7MPQ2?de=ana#x ",
        ] {
            assert_eq!(parse(url), Ok("K7MPQ2".into()), "{url}");
        }
        assert_eq!(parse(&invite("K7MPQ2")), Ok("K7MPQ2".into()));
    }

    #[test]
    fn codul_qr_are_marcajele_din_colturi() {
        let qr = qr(&invite("K7MPQ2")).unwrap();
        assert_eq!(qr.size, 25);
        // Pătratele mari din colțuri: primul și ultimul modul de pe rândul 0.
        assert!(qr.path.starts_with("M0 0h1v1h-1z"));
        assert!(qr.path.contains(&format!("M{} 0h", qr.size - 1)));
        assert!(qr.path.contains(&format!("M0 {}h", qr.size - 1)));
    }

    #[test]
    fn link_strain_sau_stricat() {
        for url in [
            "",
            "natrix:",
            "natrix://",
            "natrix://join",
            "https://join/K7MPQ2",
            "natrix://leave/K7MPQ2",
            "--hidden",
        ] {
            assert_eq!(parse(url), Err(LinkError::Unknown), "{url}");
        }
        for url in [
            "natrix://join/",
            "natrix://join/K7MPQ",
            "natrix://join/K7MPQ23",
            "natrix://join/K7MPO0",
            "natrix://join/K7MPQ2/altceva",
            "natrix://join/%4B7MPQ2",
        ] {
            assert_eq!(parse(url), Err(LinkError::BadCode), "{url}");
        }
    }
}
