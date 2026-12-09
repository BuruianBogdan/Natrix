//! Codurile de invitație: format comun pentru client și server.
//!
//! 6 caractere din 32 de litere și cifre (32^6 ≈ 1 miliard de coduri).
//! Lipsesc 0/O și 1/I, ca să nu fie confundate când le dictezi la telefon
//! sau pe Discord. Generarea propriu-zisă e în server.

/// Lungimea unui cod.
pub const CODE_LEN: usize = 6;

/// Caracterele permise: A–Z fără I și O, cifrele 2–9.
pub const CODE_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Aduce un cod scris de om la forma canonică: majuscule, fără spații sau
/// cratime („k7m-pq2" => „K7MPQ2"). Întoarce `None` dacă nu e valid.
pub fn normalize_code(input: &str) -> Option<String> {
    let code: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let valid = code.len() == CODE_LEN && code.bytes().all(|b| CODE_ALPHABET.contains(&b));
    valid.then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alfabetul_nu_are_caractere_ambigue() {
        for c in [b'0', b'O', b'1', b'I'] {
            assert!(
                !CODE_ALPHABET.contains(&c),
                "{} n-ar trebui să existe",
                c as char
            );
        }
        // fără duplicate
        let mut v = CODE_ALPHABET.to_vec();
        v.sort();
        v.dedup();
        assert_eq!(v.len(), 32);
    }

    #[test]
    fn normalizeaza_ce_scrie_omul() {
        assert_eq!(normalize_code("k7mpq2").as_deref(), Some("K7MPQ2"));
        assert_eq!(normalize_code(" K7M-PQ2 ").as_deref(), Some("K7MPQ2"));
        assert_eq!(normalize_code("K7M PQ2").as_deref(), Some("K7MPQ2"));
    }

    #[test]
    fn respinge_codurile_invalide() {
        assert_eq!(normalize_code(""), None);
        assert_eq!(normalize_code("K7MPQ"), None, "prea scurt");
        assert_eq!(normalize_code("K7MPQ22"), None, "prea lung");
        assert_eq!(normalize_code("K7MPQ0"), None, "0 nu e permis");
        assert_eq!(normalize_code("KOMPQ2"), None, "O nu e permis");
        assert_eq!(normalize_code("K7MPQ!"), None);
        assert_eq!(normalize_code("Ă7MPQ2"), None);
    }
}
