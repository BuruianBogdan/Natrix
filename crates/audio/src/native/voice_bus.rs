//! Legătura dintre firul de voce și mixerul motorului audio.
//!
//! Vocea NU deschide alt stream spre placa de sunet: scrie într-un ring
//! lock-free pe care callback-ul existent îl adună peste muzică. Când se
//! schimbă placa de sunet, motorul se reconstruiește și are un ring nou;
//! `VoiceBus` e „ghișeul" prin care firul de voce îl primește pe cel curent.

use rtrb::Producer;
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

/// Ghișeul: motorul lasă aici capătul nou, firul de voce îl ia. (Mutex-ul nu
/// e atins niciodată din callback-ul audio.)
#[derive(Clone, Default)]
pub struct VoiceBus(Arc<Mutex<Option<VoiceSink>>>);

impl VoiceBus {
    pub(super) fn offer(&self, sink: VoiceSink) {
        *self.0.lock().unwrap() = Some(sink);
    }

    /// Capătul curent, dacă n-a fost luat deja.
    pub fn take(&self) -> Option<VoiceSink> {
        self.0.lock().unwrap().take()
    }

    /// Îl pune înapoi când vocea se oprește, pentru următoarea intrare în voce.
    pub fn give_back(&self, sink: VoiceSink) {
        let mut slot = self.0.lock().unwrap();
        if slot.is_none() && !sink.is_closed() {
            *slot = Some(sink);
        }
    }
}
