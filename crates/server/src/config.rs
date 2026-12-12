//! Configurarea serverului, citită din variabile de mediu.

use std::net::SocketAddr;
use std::time::Duration;

/// Toate setările serverului.
#[derive(Debug, Clone)]
pub struct Config {
    /// Adresa pe care ascultă (`NATRIX_HOST`, `NATRIX_PORT`).
    pub addr: SocketAddr,
    /// URL-ul bazei de date SQLite (`NATRIX_DATABASE`),
    /// ex. `sqlite://natrix-server.db` sau `sqlite::memory:`.
    pub database_url: String,
    /// Cât așteptăm un membru deconectat înainte să-l scoatem
    /// (`NATRIX_RECONNECT_GRACE_SECS`, implicit 60).
    pub reconnect_grace: Duration,
    /// După cât timp se șterge o cameră goală
    /// (`NATRIX_EMPTY_ROOM_TTL_SECS`, implicit 300).
    pub empty_room_ttl: Duration,
    /// Cu cât în viitor programăm o comandă de redare, ca toți membrii să o
    /// primească înainte de momentul execuției (`NATRIX_SCHEDULE_LEAD_MS`, implicit 300).
    pub schedule_lead: Duration,
    /// Cât așteptăm ca membrii să încarce o piesă nouă
    /// (`NATRIX_READY_TIMEOUT_MS`, implicit 5000).
    pub ready_timeout: Duration,
    /// Adresa UDP a releului de voce (`NATRIX_VOICE_PORT`, implicit 8090;
    /// `0` = fără voce). `None` = fără voce (implicit în teste).
    pub voice_addr: Option<SocketAddr>,
}

/// Portul UDP implicit al releului de voce.
pub const DEFAULT_VOICE_PORT: u16 = 8090;

impl Default for Config {
    fn default() -> Self {
        Self {
            addr: SocketAddr::from(([0, 0, 0, 0], 8080)),
            database_url: "sqlite://natrix-server.db".into(),
            reconnect_grace: Duration::from_secs(60),
            empty_room_ttl: Duration::from_secs(300),
            schedule_lead: Duration::from_millis(300),
            ready_timeout: Duration::from_secs(5),
            voice_addr: None,
        }
    }
}

impl Config {
    /// Citește configurarea din mediu; ce lipsește rămâne la valoarea implicită.
    pub fn from_env() -> Result<Self, String> {
        let mut c = Self::default();
        let host = var("NATRIX_HOST").unwrap_or_else(|| "0.0.0.0".into());
        let port: u16 = parse("NATRIX_PORT")?.unwrap_or(8080);
        c.addr = format!("{host}:{port}")
            .parse()
            .map_err(|e| format!("NATRIX_HOST/NATRIX_PORT invalide: {e}"))?;
        if let Some(db) = var("NATRIX_DATABASE") {
            // Acceptăm și o cale simplă de fișier.
            c.database_url = if db.starts_with("sqlite:") {
                db
            } else {
                format!("sqlite://{db}")
            };
        }
        if let Some(s) = parse("NATRIX_RECONNECT_GRACE_SECS")? {
            c.reconnect_grace = Duration::from_secs(s);
        }
        if let Some(s) = parse("NATRIX_EMPTY_ROOM_TTL_SECS")? {
            c.empty_room_ttl = Duration::from_secs(s);
        }
        if let Some(ms) = parse("NATRIX_SCHEDULE_LEAD_MS")? {
            c.schedule_lead = Duration::from_millis(ms);
        }
        if let Some(ms) = parse("NATRIX_READY_TIMEOUT_MS")? {
            c.ready_timeout = Duration::from_millis(ms);
        }
        let voice_port: u16 = parse("NATRIX_VOICE_PORT")?.unwrap_or(DEFAULT_VOICE_PORT);
        c.voice_addr = (voice_port != 0).then(|| SocketAddr::new(c.addr.ip(), voice_port));
        Ok(c)
    }
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn parse<T: std::str::FromStr>(name: &str) -> Result<Option<T>, String> {
    var(name)
        .map(|v| {
            v.parse()
                .map_err(|_| format!("{name}={v} nu e un număr valid"))
        })
        .transpose()
}
