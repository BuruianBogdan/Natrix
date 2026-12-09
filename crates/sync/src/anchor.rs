//! Ancora de timp a camerei: din ea se calculează poziția curentă.

use natrix_protocol::RoomPlayback;

/// Poziția în piesă (ms) la momentul `server_now_ms` (ceasul serverului).
///
/// - În pauză: poziția din ancoră, neschimbată.
/// - În redare: poziția din ancoră + cât timp a trecut de la ancoră.
/// - Dacă ancora e în viitor (pornire programată), poziția e încă cea din
///   ancoră: piesa „așteaptă" momentul de start.
///
/// Un membru care intră târziu apelează exact funcția asta cu ancora din
/// `RoomJoined` și știe imediat de unde să pornească.
pub fn current_position(anchor: &RoomPlayback, server_now_ms: u64) -> u64 {
    if anchor.paused {
        return anchor.position_ms;
    }
    let elapsed = server_now_ms.saturating_sub(anchor.at_server_ms);
    anchor.position_ms.saturating_add(elapsed)
}

/// `true` dacă redarea a început deja la `server_now_ms` (nu e în pauză și
/// momentul ancorei a trecut).
pub fn has_started(anchor: &RoomPlayback, server_now_ms: u64) -> bool {
    !anchor.paused && server_now_ms >= anchor.at_server_ms
}

#[cfg(test)]
mod tests {
    use super::*;
    use natrix_protocol::TrackId;

    fn anchor(position_ms: u64, at_server_ms: u64, paused: bool) -> RoomPlayback {
        RoomPlayback {
            track_id: TrackId::from_content(b"piesa"),
            queue_item_id: "q1".into(),
            position_ms,
            at_server_ms,
            paused,
            waiting: false,
            version: 1,
        }
    }

    #[test]
    fn in_redare_pozitia_avanseaza_cu_timpul() {
        let a = anchor(30_000, 100_000, false);
        assert_eq!(current_position(&a, 100_000), 30_000);
        assert_eq!(current_position(&a, 101_500), 31_500);
        assert_eq!(current_position(&a, 160_000), 90_000);
        assert!(has_started(&a, 100_000));
    }

    #[test]
    fn in_pauza_pozitia_ramane_pe_loc() {
        let a = anchor(30_000, 100_000, true);
        assert_eq!(current_position(&a, 100_000), 30_000);
        assert_eq!(current_position(&a, 999_999), 30_000);
        assert!(!has_started(&a, 999_999));
    }

    #[test]
    fn pornire_programata_in_viitor() {
        // Serverul a spus: „porniți de la 0 la ora 100.150" (peste 150 ms).
        let a = anchor(0, 100_150, false);
        assert_eq!(current_position(&a, 100_000), 0, "încă n-a pornit");
        assert!(!has_started(&a, 100_000));
        assert_eq!(current_position(&a, 100_150), 0);
        assert_eq!(current_position(&a, 100_400), 250);
    }

    #[test]
    fn cine_intra_tarziu_porneste_de_unde_trebuie() {
        // Ana a pornit piesa de la 0 la ora 50.000; Bob intră la ora 95.000.
        let a = anchor(0, 50_000, false);
        assert_eq!(current_position(&a, 95_000), 45_000);
    }

    #[test]
    fn fara_depasiri_numerice() {
        let a = anchor(u64::MAX - 5, 0, false);
        assert_eq!(current_position(&a, 1_000), u64::MAX);
    }
}
