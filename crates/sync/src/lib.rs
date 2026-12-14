//! Sincronizarea Natrix: logică pură, fără rețea și fără Tauri.
//!
//! Două piese:
//!
//! 1. [`ClockSync`] estimează diferența (offset-ul) dintre ceasul local și
//!    ceasul serverului, din schimburi Ping/Pong în stil NTP, după modelul
//!    Jellyfin SyncPlay (vezi docs/PLAN.md). Cu ea poți traduce „momentul T
//!    pe ceasul serverului" în „momentul T' pe ceasul meu".
//! 2. [`current_position`] calculează, din ancora camerei
//!    ([`RoomPlayback`]), unde ar trebui să fie piesa ACUM.
//! 3. [`DriftController`] decide cum corectăm playerul local când se
//!    îndepărtează de poziția așteptată (nimic / viteză / seek).
//!
//! Împreună: serverul spune „piesa X pornește de la 0 la ora de server
//! 10.000"; fiecare client o traduce pe ceasul lui și pornește exact atunci.
//!
//! Tot ce e aici primește timpul ca parametru (nu citește singur ceasul),
//! ca să poată fi testat determinist cu ceasuri simulate.

mod anchor;
mod calibration;
mod clock;
mod drift;

pub use anchor::{current_position, has_started};
pub use calibration::{LatencyEstimate, estimate_latency};
pub use clock::{ClockConfig, ClockSync, Sample};
pub use drift::{Correction, DriftConfig, DriftController};
pub use natrix_protocol::RoomPlayback;

/// Ritmurile modului economic (fereastra ascunsă, de obicei în timpul unui
/// joc). Stau aici ca simularea de precizie să le verifice pe cele reale.
pub mod low_power {
    use std::time::Duration;

    /// Pauza dintre Ping-uri, după ce estimarea ceasului e stabilă.
    pub const PING_INTERVAL: Duration = Duration::from_secs(20);
    /// Pauza dintre verificările de drift, cât nu e nimic de corectat.
    pub const DRIFT_INTERVAL: Duration = Duration::from_secs(2);
}
