//! Generarea codurilor de invitație (formatul e în `natrix_protocol`).

use natrix_protocol::{CODE_ALPHABET, CODE_LEN};
use rand::RngExt;

/// Un cod aleator de 6 caractere, ex. „K7MPQ2".
///
/// `rand::rng()` e un generator criptografic, deci codurile nu pot fi
/// ghicite din codurile văzute anterior.
pub fn generate_code() -> String {
    let mut rng = rand::rng();
    (0..CODE_LEN)
        .map(|_| CODE_ALPHABET[rng.random_range(0..CODE_ALPHABET.len())] as char)
        .collect()
}

/// Un secret aleator (32 de octeți, hex) – token-ul unui dispozitiv.
pub fn generate_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// ID public pentru un dispozitiv: 10 caractere din același alfabet.
pub fn generate_device_id() -> String {
    let mut rng = rand::rng();
    (0..10)
        .map(|_| CODE_ALPHABET[rng.random_range(0..CODE_ALPHABET.len())] as char)
        .collect()
}

/// ID pentru un element din coadă (8 caractere).
pub fn generate_item_id() -> String {
    let mut rng = rand::rng();
    (0..8)
        .map(|_| CODE_ALPHABET[rng.random_range(0..CODE_ALPHABET.len())] as char)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use natrix_protocol::normalize_code;
    use std::collections::HashSet;

    #[test]
    fn codul_are_formatul_corect() {
        for _ in 0..1000 {
            let code = generate_code();
            assert_eq!(code.len(), 6);
            // Un cod generat trece de validarea folosită la JoinRoom.
            assert_eq!(normalize_code(&code).as_deref(), Some(code.as_str()));
            assert!(!code.contains(['0', 'O', '1', 'I']));
        }
    }

    #[test]
    fn codurile_sunt_variate() {
        // 32^6 ≈ 1 miliard de coduri: 10.000 de coduri nu ar trebui să se repete
        // (probabilitatea unei coliziuni e ~5%; tolerăm câteva).
        let codes: HashSet<_> = (0..10_000).map(|_| generate_code()).collect();
        assert!(codes.len() > 9_990, "prea multe coduri repetate");
    }

    #[test]
    fn folosesc_tot_alfabetul() {
        let seen: HashSet<char> = (0..2_000)
            .flat_map(|_| generate_code().chars().collect::<Vec<_>>())
            .collect();
        assert_eq!(seen.len(), 32);
    }

    #[test]
    fn tokenurile_sunt_lungi_si_unice() {
        let a = generate_token();
        assert_eq!(a.len(), 64);
        assert_ne!(a, generate_token());
    }
}
