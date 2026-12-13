//! Registrul camerelor deschise: cod -> adresa actorului.
//!
//! Aici avem totuși un `Mutex`, dar unul minuscul: îl ținem doar cât
//! căutăm/inserăm/ștergem în `HashMap`, fără `.await` în timp ce e luat.
//! Toată logica unei camere stă în actorul ei (vezi `room.rs`).

use crate::code::generate_code;
use crate::db::Db;
use crate::room::{RoomHandle, RoomTimings, spawn_room};
use crate::voice::VoiceRelay;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub struct Registry {
    rooms: Mutex<HashMap<String, RoomHandle>>,
    db: Db,
    timings: RoomTimings,
    /// Releul de voce, dacă serverul îl are pornit.
    voice: Option<Arc<VoiceRelay>>,
}

impl Registry {
    pub fn new(db: Db, timings: RoomTimings, voice: Option<Arc<VoiceRelay>>) -> Arc<Self> {
        Arc::new(Self {
            rooms: Mutex::new(HashMap::new()),
            db,
            timings,
            voice,
        })
    }

    pub fn voice(&self) -> Option<&VoiceRelay> {
        self.voice.as_deref()
    }

    /// Creează o cameră cu un cod nou, unic printre camerele deschise.
    pub async fn create(self: &Arc<Self>, created_by: &str) -> Result<RoomHandle, sqlx::Error> {
        let code = loop {
            let code = generate_code();
            if !self.rooms.lock().unwrap().contains_key(&code) {
                break code;
            }
        };
        let db_id = self.db.room_created(&code, created_by).await?;
        let handle = spawn_room(code.clone(), db_id, self.timings, Arc::clone(self));
        // Practic imposibil ca între timp să fi apărut același cod
        // (1 la un miliard); dacă totuși da, camera veche rămâne accesibilă.
        self.rooms
            .lock()
            .unwrap()
            .entry(code)
            .or_insert_with(|| handle.clone());
        Ok(handle)
    }

    /// Caută o cameră deschisă după cod (deja normalizat).
    pub fn get(&self, code: &str) -> Option<RoomHandle> {
        self.rooms.lock().unwrap().get(code).cloned()
    }

    /// Numărul de camere deschise.
    pub fn len(&self) -> usize {
        self.rooms.lock().unwrap().len()
    }

    /// Apelat de actorul unei camere când se închide.
    pub(crate) async fn remove(&self, code: &str, db_id: i64) {
        self.rooms.lock().unwrap().remove(code);
        if let Err(e) = self.db.room_closed(db_id).await {
            tracing::warn!("nu pot marca închiderea camerei {code}: {e}");
        }
    }
}
