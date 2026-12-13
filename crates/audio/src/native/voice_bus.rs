//! Legătura dintre firele de voce și mixerul motorului audio.
//!
//! Vocea NU deschide alt stream spre placa de sunet: scrie într-un ring
//! lock-free pe care callback-ul existent îl adună peste muzică. Când se
//! schimbă placa de sunet, motorul se reconstruiește și are ring-uri noi;
//! `VoiceBus` e „ghișeul" prin care firele de voce le primesc pe cele curente.
//!
//! ```text
//!  redarea vocii ──VoiceSink──► mixer ──► placa de sunet
//!                                 │
//!  microfon (ecou) ◄─EchoReference┘  mixul final (muzică + voce)
//! ```

use rtrb::{Consumer, Producer};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// Capătul în care firul de voce scrie eșantioane stereo intercalate, la
/// rata plăcii de sunet.
pub struct VoiceSink {
    producer: Producer<f32>,
    rate: u32,
}

impl VoiceSink {
    pub(super) fn new(producer: Producer<f32>, rate: u32) -> Self {
        Self { producer, rate }
    }

    /// Rata plăcii de sunet (Hz).
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Câte cadre așteaptă să fie redate.
    pub fn queued(&self) -> usize {
        (self.producer.buffer().capacity() - self.producer.slots()) / 2
    }

    /// Adaugă eșantioane mono (pe ambele canale). Ce nu încape se pierde.
    pub fn push_mono(&mut self, samples: &[f32]) {
        let n = samples.len().min(self.producer.slots() / 2);
        for &s in &samples[..n] {
            let _ = self.producer.push(s);
            let _ = self.producer.push(s);
        }
    }

    /// Motorul care citea din ring s-a închis (ex. s-a schimbat placa).
    pub fn is_closed(&self) -> bool {
        self.producer.is_abandoned()
    }
}

/// Ce iese pe difuzor (mono, la rata plăcii): referința pentru anularea ecoului.
pub struct EchoReference {
    consumer: Consumer<f32>,
    rate: u32,
}

impl EchoReference {
    pub(super) fn new(consumer: Consumer<f32>, rate: u32) -> Self {
        Self { consumer, rate }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Mută tot ce s-a redat de la ultimul apel la coada lui `out`.
    pub fn read(&mut self, out: &mut Vec<f32>) {
        let n = self.consumer.slots();
        if let Ok(chunk) = self.consumer.read_chunk(n) {
            let (a, b) = chunk.as_slices();
            out.extend_from_slice(a);
            out.extend_from_slice(b);
            chunk.commit_all();
        }
    }

    pub fn is_closed(&self) -> bool {
        self.consumer.is_abandoned()
    }
}

/// Comenzile spre mixer. Doar atomice: le citește callback-ul audio.
#[derive(Debug)]
pub struct VoiceMix {
    /// Cu cât scade muzica cât vorbește cineva (dB, ca biți de `f32`; 0 = deloc).
    duck_db: AtomicU32,
    speaking: AtomicBool,
    /// Cineva citește referința pentru ecou; altfel nu o mai scriem.
    reference: AtomicBool,
}

/// Cât scade implicit muzica sub voce.
pub const DEFAULT_DUCK_DB: f32 = 12.0;

impl Default for VoiceMix {
    fn default() -> Self {
        Self {
            duck_db: AtomicU32::new(DEFAULT_DUCK_DB.to_bits()),
            speaking: AtomicBool::new(false),
            reference: AtomicBool::new(false),
        }
    }
}

impl VoiceMix {
    pub fn set_duck_db(&self, db: f32) {
        self.duck_db.store(db.clamp(0.0, 30.0).to_bits(), Relaxed);
    }

    /// Vorbește cineva chiar acum?
    pub fn set_speaking(&self, speaking: bool) {
        self.speaking.store(speaking, Relaxed);
    }

    pub fn speaking(&self) -> bool {
        self.speaking.load(Relaxed)
    }

    pub fn set_reference_wanted(&self, wanted: bool) {
        self.reference.store(wanted, Relaxed);
    }

    pub(super) fn reference_wanted(&self) -> bool {
        self.reference.load(Relaxed)
    }

    /// Factorul cu care se înmulțește muzica acum (1 = neschimbată).
    pub(super) fn music_gain(&self) -> f32 {
        if self.speaking() {
            10f32.powf(-f32::from_bits(self.duck_db.load(Relaxed)) / 20.0)
        } else {
            1.0
        }
    }
}

#[derive(Default)]
struct Inner {
    sink: Mutex<Option<VoiceSink>>,
    reference: Mutex<Option<EchoReference>>,
    mix: Arc<VoiceMix>,
}

/// Ghișeul: motorul lasă aici capetele noi, firele de voce le iau. (Mutex-urile
/// nu sunt atinse niciodată din callback-ul audio.)
#[derive(Clone, Default)]
pub struct VoiceBus(Arc<Inner>);

impl VoiceBus {
    pub(super) fn offer(&self, sink: VoiceSink, reference: EchoReference) {
        *self.0.sink.lock().unwrap() = Some(sink);
        *self.0.reference.lock().unwrap() = Some(reference);
    }

    /// Comenzile spre mixer (ducking). Supraviețuiesc schimbării plăcii.
    pub fn mix(&self) -> &Arc<VoiceMix> {
        &self.0.mix
    }

    /// Capătul curent, dacă n-a fost luat deja.
    pub fn take(&self) -> Option<VoiceSink> {
        self.0.sink.lock().unwrap().take()
    }

    /// Îl pune înapoi când vocea se oprește, pentru următoarea intrare în voce.
    pub fn give_back(&self, sink: VoiceSink) {
        let mut slot = self.0.sink.lock().unwrap();
        if slot.is_none() && !sink.is_closed() {
            *slot = Some(sink);
        }
    }

    pub fn take_reference(&self) -> Option<EchoReference> {
        self.0.reference.lock().unwrap().take()
    }

    pub fn give_back_reference(&self, reference: EchoReference) {
        let mut slot = self.0.reference.lock().unwrap();
        if slot.is_none() && !reference.is_closed() {
            *slot = Some(reference);
        }
    }
}
