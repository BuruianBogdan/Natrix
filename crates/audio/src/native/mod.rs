//! Motorul audio propriu: symphonia (decodare) + rubato (resampling și
//! viteză variabilă) + cpal (ieșire), cu poziție la nivel de eșantion.
//!
//! ```text
//! fișier ─► [natrix-decode] symphonia → stereo → rubato (rata plăcii × viteză)
//!                 │ evenimente: segment / poziție          │
//!                 ▼                                        ▼
//!         [actorul audio] ◄── contoare atomice ── ring buffer lock-free (rtrb)
//!          poziție, drift                                  │
//!                                     [callback cpal] ◄────┘ volum cu rampă + mixer
//! ```

pub mod device;
pub mod feeder;
pub mod output;
pub mod renderer;
pub mod voice_bus;

pub use device::{Capture, DeviceChoice, output_devices};
pub use output::{EngineStats, NativeOutput};
pub use voice_bus::{DEFAULT_DUCK_DB, EchoReference, VoiceBus, VoiceMix, VoiceSink};
