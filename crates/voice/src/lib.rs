//! Vocea Natrix: microfon → Opus → QUIC → jitter buffer → mixer.
//!
//! ```text
//!  microfon ─► [fir natrix-voice-mic] 48 kHz, poartă (PTT/VAD), Opus
//!                        │ datagrame QUIC (~80 octeți la 20 ms)
//!                        ▼
//!                  releul din server (nu decodează, doar retransmite)
//!                        │
//!                        ▼
//!  difuzor ◄─ mixer ◄─ [fir natrix-voice-out] jitter buffer + decodor per vorbitor
//!             (motorul audio existent, a doua intrare)
//! ```
//!
//! Modulele:
//! - [`capture`]: microfonul (cpal) și firul lui;
//! - [`process`]: trece-sus, anularea ecoului, suprimarea zgomotului, AGC;
//! - [`transmit`]: push-to-talk / activare vocală, numerotarea pachetelor;
//! - [`codec`]: Opus (FEC, DTX, ascunderea pierderilor);
//! - [`transport`]: conexiunea QUIC, cu certificatul verificat prin amprentă;
//! - [`jitter`]: jitter buffer-ul adaptiv (logică pură, testabilă);
//! - [`playout`]: decodarea și mixarea vorbitorilor;
//! - [`permission`]: avem voie la microfon?
//! - [`mic_test`]: testul de microfon;
//! - [`manager`]: [`Voice`], care le leagă și reintră singur în voce.

pub mod capture;
pub mod codec;
pub mod controls;
pub mod jitter;
pub mod manager;
pub mod mic_test;
pub mod permission;
pub mod playout;
pub mod process;
pub mod resample;
pub mod transmit;
pub mod transport;

pub use capture::{InputChoice, input_devices};
pub use controls::{VoiceControls, VoiceMode};
pub use manager::{Voice, VoiceConfig, VoiceState, VoiceStats, VoiceStatus};
pub use mic_test::TestState;
