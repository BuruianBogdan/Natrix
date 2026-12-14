//! Linkurile `natrix://join/<cod>`.

use natrix_protocol::normalize_code;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    #[error("linkul nu e unul Natrix")]
    Unknown,
    #[error("codul din link nu e valid")]
    BadCode,
}

/// Linkul de invitație într-o cameră.
pub fn invite(code: &str) -> String {
    format!("natrix://join/{code}")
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
