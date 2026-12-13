//! Testul de microfon: înregistrăm câteva secunde, apoi le redăm.
//!
//! Trece prin exact același drum ca vocea trimisă prietenilor (prelucrare,
//! poartă, AGC, Opus, jitter buffer), doar că pachetele rămân pe calculator.
//! Deci dacă pragul e prea sus sau zgomotul se aude, se vede și la test.
//! Redăm după înregistrare, nu în direct: din boxe ar ieși microfonie.

use crate::capture::{Capture, CaptureSink, InputChoice, OnMicError};
use crate::codec::DEFAULT_BITRATE;
use crate::controls::VoiceControls;
use crate::playout::Arrival;
use crate::transmit::PacketNumbers;
use natrix_audio::VoiceBus;
use serde::Serialize;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::task::AbortHandle;

/// Cât înregistrăm.
pub const RECORD_TIME: Duration = Duration::from_secs(5);
/// Cât lăsăm să se audă coada redării (jitter buffer + mixer).
const TAIL: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum TestState {
    Off,
    Recording,
    Playing,
}

type Packets = Arc<Mutex<Vec<(Duration, Vec<u8>)>>>;

pub struct MicTest {
    id: u16,
    /// `Some` cât înregistrăm.
    capture: Option<Capture>,
    packets: Packets,
    /// Cronometrul sau redarea în curs.
    task: AbortHandle,
}

impl Drop for MicTest {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl MicTest {
    /// Pornește înregistrarea; `done` e chemat când expiră timpul.
    pub fn record(
        id: u16,
        input: InputChoice,
        controls: Arc<VoiceControls>,
        bus: VoiceBus,
        error: OnMicError,
        done: impl FnOnce() + Send + 'static,
    ) -> Result<Self, String> {
        let packets = Packets::default();
        let (recorded, start) = (Arc::clone(&packets), Instant::now());
        let sink = CaptureSink {
            packet: Box::new(move |p| {
                let mut p = p.to_vec();
                p[..2].copy_from_slice(&id.to_be_bytes());
                recorded.lock().unwrap().push((start.elapsed(), p));
            }),
            speaking: Box::new(|_| {}),
            error,
        };
        let capture = Capture::start(
            input,
            DEFAULT_BITRATE,
            controls,
            bus,
            sink,
            PacketNumbers::default(),
            true,
        )?;
        let task = tokio::spawn(async move {
            tokio::time::sleep(RECORD_TIME).await;
            done();
        });
        Ok(Self {
            id,
            capture: Some(capture),
            packets,
            task: task.abort_handle(),
        })
    }

    pub fn id(&self) -> u16 {
        self.id
    }

    pub fn is_playing(&self) -> bool {
        self.capture.is_none()
    }

    /// Oprește înregistrarea și o redă; `done` e chemat la final.
    pub fn play(
        &mut self,
        playout: Sender<Arrival>,
        done: impl FnOnce() + Send + 'static,
    ) -> Result<(), String> {
        self.capture = None;
        self.task.abort();
        let packets = std::mem::take(&mut *self.packets.lock().unwrap());
        let Some(first) = packets.first().map(|(at, _)| *at) else {
            return Err("nu s-a auzit nimic: vorbește mai tare sau coboară pragul".into());
        };
        let start = tokio::time::Instant::now();
        let task = tokio::spawn(async move {
            for (at, packet) in packets {
                tokio::time::sleep_until(start + (at - first)).await;
                if playout.send((packet.into(), Instant::now())).is_err() {
                    break;
                }
            }
            tokio::time::sleep(TAIL).await;
            done();
        });
        self.task = task.abort_handle();
        Ok(())
    }
}
