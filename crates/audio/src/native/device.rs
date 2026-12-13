//! Dispozitivul de ieșire: placa de sunet reală (cpal) sau una falsă, pentru
//! teste fără placă de sunet (CI). Ambele cheamă `Renderer::render` la fel.

use super::renderer::{Renderer, Shared};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Ce a „ieșit pe difuzor" la un dispozitiv fals (pentru teste).
pub type Capture = Arc<Mutex<Vec<f32>>>;

/// Ce dispozitiv folosim.
#[derive(Debug, Clone)]
pub enum DeviceChoice {
    /// Placa de sunet reală; `None` = cea implicită a sistemului.
    System(Option<String>),
    /// Dispozitiv simulat: cheamă callback-ul în timp real, din `period` în
    /// `period`, cu latența raportată `latency` și ceasul plăcii mai rapid /
    /// mai lent cu `skew` (1.0 = exact).
    Fake {
        rate: u32,
        latency: Duration,
        period: Duration,
        skew: f64,
        /// Dacă e dat, tot ce se redă se adaugă aici (stereo intercalat).
        capture: Option<Capture>,
        /// `true` = „căștile au fost scoase": dispozitivul se oprește și nu se
        /// mai poate deschide.
        unplugged: Arc<AtomicBool>,
    },
}

impl DeviceChoice {
    pub fn fake(rate: u32) -> Self {
        Self::Fake {
            rate,
            latency: Duration::from_millis(20),
            period: Duration::from_millis(10),
            skew: 1.0,
            capture: None,
            unplugged: Arc::default(),
        }
    }
}

/// Numele dispozitivelor de ieșire (pentru lista din setări).
pub fn output_devices() -> Vec<String> {
    let host = cpal::default_host();
    host.output_devices()
        .map(|devs| {
            devs.filter_map(|d| d.description().ok().map(|d| d.name().to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// Rata de eșantionare la care va rula dispozitivul ales.
pub fn device_rate(choice: &DeviceChoice) -> Result<u32, String> {
    match choice {
        DeviceChoice::Fake { unplugged, .. } if unplugged.load(Ordering::Relaxed) => {
            Err("dispozitivul simulat e deconectat".into())
        }
        DeviceChoice::Fake { rate, .. } => Ok(*rate),
        DeviceChoice::System(name) => {
            let device = find_device(name.as_deref())?;
            let config = device
                .default_output_config()
                .map_err(|e| format!("configurația plăcii de sunet: {e}"))?;
            Ok(config.sample_rate())
        }
    }
}

/// Placa aleasă explicit în setări e conectată? (Pentru cea implicită a
/// sistemului răspunsul e mereu da.)
pub fn is_preferred_present(choice: &DeviceChoice) -> bool {
    match choice {
        DeviceChoice::System(Some(name)) => output_devices().contains(name),
        _ => true,
    }
}

/// Eroarea înseamnă că stream-ul e mort? (Schimbarea plăcii implicite o
/// urmează sistemul singur, iar un buffer pierdut nu contează.)
fn is_fatal(kind: cpal::ErrorKind) -> bool {
    matches!(
        kind,
        cpal::ErrorKind::DeviceNotAvailable | cpal::ErrorKind::StreamInvalidated
    )
}

fn find_device(name: Option<&str>) -> Result<cpal::Device, String> {
    let host = cpal::default_host();
    if let Some(name) = name {
        let found = host.output_devices().ok().and_then(|mut devs| {
            devs.find(|d| d.description().is_ok_and(|desc| desc.name() == name))
        });
        if let Some(d) = found {
            return Ok(d);
        }
        tracing::warn!("dispozitivul „{name}” nu mai există; folosesc ieșirea implicită");
    }
    host.default_output_device()
        .ok_or_else(|| "nu există nicio placă de sunet".to_string())
}

/// Un dispozitiv pornit. Când e distrus (drop), se oprește.
pub enum RunningDevice {
    // `cpal::Stream` trebuie doar ținut în viață.
    System(#[allow(dead_code)] cpal::Stream),
    Fake {
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    },
}

impl Drop for RunningDevice {
    fn drop(&mut self) {
        if let Self::Fake { stop, thread } = self {
            stop.store(true, Ordering::Relaxed);
            if let Some(t) = thread.take() {
                let _ = t.join();
            }
        }
    }
}

/// Pornește dispozitivul cu renderer-ul dat.
pub fn start(
    choice: &DeviceChoice,
    mut renderer: Renderer,
    shared: Arc<Shared>,
) -> Result<RunningDevice, String> {
    match choice {
        DeviceChoice::Fake {
            latency,
            period,
            skew,
            capture,
            unplugged,
            ..
        } => {
            shared
                .latency_ns
                .store(latency.as_nanos() as u64, Ordering::Relaxed);
            let stop = Arc::new(AtomicBool::new(false));
            let (stop2, period, skew, rate) = (stop.clone(), *period, *skew, shared.device_rate);
            let (capture, unplugged) = (capture.clone(), unplugged.clone());
            let thread = std::thread::Builder::new()
                .name("natrix-fake-device".into())
                .spawn(move || {
                    // Un buffer alocat o singură dată, ca la o placă reală.
                    let frames = (period.as_secs_f64() * rate as f64 * skew).round() as usize;
                    let mut buf = vec![0.0f32; frames * 2];
                    let mut next = Instant::now();
                    while !stop2.load(Ordering::Relaxed) {
                        if unplugged.load(Ordering::Relaxed) {
                            shared.lost.store(true, Ordering::Relaxed);
                            return;
                        }
                        renderer.render(&mut buf, 2);
                        // (Doar dispozitivul fals, pe firul lui: aici un lock e permis.)
                        if let Some(c) = &capture {
                            c.lock().unwrap().extend_from_slice(&buf);
                        }
                        next += period;
                        std::thread::sleep(next.saturating_duration_since(Instant::now()));
                    }
                })
                .map_err(|e| e.to_string())?;
            Ok(RunningDevice::Fake {
                stop,
                thread: Some(thread),
            })
        }
        DeviceChoice::System(name) => {
            let device = find_device(name.as_deref())?;
            let supported = device
                .default_output_config()
                .map_err(|e| format!("configurația plăcii de sunet: {e}"))?;
            let format = supported.sample_format();
            let config = supported.config();
            let channels = config.channels as usize;
            let state = shared.clone();
            let on_error = move |e: cpal::Error| {
                tracing::warn!("ieșirea audio: {e}");
                if is_fatal(e.kind()) {
                    state.lost.store(true, Ordering::Relaxed);
                }
            };
            let stream = match format {
                cpal::SampleFormat::F32 => device.build_output_stream::<f32, _, _>(
                    config,
                    move |data, info| {
                        store_latency(&shared, info);
                        renderer.render(data, channels);
                    },
                    on_error,
                    None,
                ),
                cpal::SampleFormat::I16 => {
                    // Plăci care vor întregi: randăm în f32 într-un buffer
                    // alocat dinainte (suficient de mare), apoi convertim.
                    let mut scratch = vec![0.0f32; 1 << 16];
                    device.build_output_stream::<i16, _, _>(
                        config,
                        move |data, info| {
                            store_latency(&shared, info);
                            let n = data.len().min(scratch.len());
                            renderer.render(&mut scratch[..n], channels);
                            for (o, s) in data.iter_mut().zip(&scratch[..n]) {
                                *o = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                            }
                        },
                        on_error,
                        None,
                    )
                }
                other => return Err(format!("format de eșantion nesuportat: {other:?}")),
            }
            .map_err(|e| format!("nu pot deschide ieșirea audio: {e}"))?;
            stream
                .play()
                .map_err(|e| format!("nu pot porni ieșirea audio: {e}"))?;
            Ok(RunningDevice::System(stream))
        }
    }
}

/// Latența raportată de cpal: de la callback până când primul eșantion
/// scris acum ajunge la difuzor (buffer + latența dispozitivului).
#[inline]
fn store_latency(shared: &Shared, info: &cpal::OutputCallbackInfo) {
    let ts = info.timestamp();
    if let Some(d) = ts.playback.checked_duration_since(ts.callback) {
        shared
            .latency_ns
            .store(d.as_nanos() as u64, Ordering::Relaxed);
    }
}
