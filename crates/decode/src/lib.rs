//! Decodarea fișierelor audio cu `symphonia`: mp3, flac, ogg/vorbis, wav,
//! m4a/aac. Produce eșantioane `f32` intercalate (L R L R …), pe canalele și
//! la rata de eșantionare ale fișierului; conversia la rata plăcii de sunet o
//! face motorul audio.
//!
//! Același decodor e folosit și de bibliotecă pentru hash-ul pieselor, deci
//! „ce se aude" și „ce identifică piesa" vin din aceleași eșantioane.
//!
//! Setările copiază exact ce făcea înainte rodio (aceeași versiune de
//! symphonia, `enable_gapless`, conversie prin `SampleBuffer<f32>`), ca
//! `TrackId`-urile deja calculate să rămână valabile.

use std::fs::File;
use std::path::Path;
use std::time::Duration;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, Decoder, DecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::{Time, TimeBase};

/// Erorile decodării.
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("nu pot deschide fișierul: {0}")]
    Io(#[from] std::io::Error),
    #[error("format nerecunoscut sau nesuportat: {0}")]
    Unsupported(String),
    #[error("eroare de decodare: {0}")]
    Decode(String),
    #[error("seek eșuat: {0}")]
    Seek(String),
}

impl From<SymError> for DecodeError {
    fn from(e: SymError) -> Self {
        match e {
            SymError::IoError(io) => Self::Io(io),
            SymError::Unsupported(m) => Self::Unsupported(m.to_string()),
            other => Self::Decode(other.to_string()),
        }
    }
}

/// Un bloc decodat: eșantioane intercalate + câte canale are.
pub struct Block<'a> {
    pub samples: &'a [f32],
    pub channels: usize,
}

/// Un fișier deschis pentru decodare.
pub struct SourceDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    sample_rate: u32,
    channels: usize,
    duration: Option<Duration>,
    time_base: Option<TimeBase>,
    buf: Option<SampleBuffer<f32>>,
    /// Cadre de aruncat la începutul următorului bloc (seek precis).
    skip_frames: usize,
}

impl SourceDecoder {
    /// Deschide și pregătește fișierul.
    pub fn open(path: &Path) -> Result<Self, DecodeError> {
        let file = File::open(path)?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let format_opts = FormatOptions {
            // Taie liniștea adăugată de encoder (mp3/aac): piesele se leagă fără pauză.
            enable_gapless: true,
            ..Default::default()
        };
        let probed = symphonia::default::get_probe().format(
            &hint,
            mss,
            &format_opts,
            &MetadataOptions::default(),
        )?;
        let format = probed.format;
        // Ca rodio: pista implicită, altfel prima pistă cu un codec cunoscut.
        let track = format
            .default_track()
            .filter(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .or_else(|| {
                format
                    .tracks()
                    .iter()
                    .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            })
            .ok_or_else(|| DecodeError::Unsupported("nicio pistă audio".into()))?;
        let params = &track.codec_params;
        let sample_rate = params
            .sample_rate
            .ok_or_else(|| DecodeError::Unsupported("rată de eșantionare necunoscută".into()))?;
        let channels = params.channels.map_or(0, |c| c.count());
        let time_base = params.time_base;
        let duration = match (params.n_frames, time_base) {
            (Some(n), Some(tb)) => Some(time_to_duration(tb.calc_time(n))),
            (Some(n), None) => Some(Duration::from_secs_f64(n as f64 / sample_rate as f64)),
            _ => None,
        };
        let track_id = track.id;
        let decoder = symphonia::default::get_codecs().make(params, &DecoderOptions::default())?;
        Ok(Self {
            format,
            decoder,
            track_id,
            sample_rate,
            channels,
            duration,
            time_base,
            buf: None,
            skip_frames: 0,
        })
    }

    /// Rata de eșantionare a fișierului (Hz).
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Numărul de canale (cunoscut sigur după primul bloc decodat).
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Durata, dacă formatul o declară.
    pub fn duration(&self) -> Option<Duration> {
        self.duration
    }

    /// Următorul bloc de eșantioane intercalate, sau `None` la final.
    /// Pachetele stricate sunt sărite (ca în rodio), nu opresc redarea.
    pub fn next_block(&mut self) -> Option<Block<'_>> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                // Sfârșitul fișierului (sau o eroare de citire): gata.
                Err(_) => return None,
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            let decoded = match self.decoder.decode(&packet) {
                Ok(d) => d,
                Err(SymError::DecodeError(_)) => continue,
                Err(_) => return None,
            };
            let spec = *decoded.spec();
            self.channels = spec.channels.count();
            let capacity = decoded.capacity() as u64;
            let buf = match &mut self.buf {
                Some(b) if b.capacity() >= decoded.capacity() => b,
                slot => slot.insert(SampleBuffer::<f32>::new(capacity, spec)),
            };
            buf.copy_interleaved_ref(decoded);
            let samples = buf.samples();
            let skip = (self.skip_frames * self.channels).min(samples.len());
            self.skip_frames -= skip / self.channels.max(1);
            if skip == samples.len() {
                continue;
            }
            // Re-împrumut pentru a întoarce felia (după actualizarea `skip_frames`).
            let samples = self.buf.as_ref().unwrap().samples();
            return Some(Block {
                samples: &samples[skip..],
                channels: self.channels,
            });
        }
    }

    /// Sare la `position` cu precizie de eșantion. Întoarce poziția reală
    /// (poate fi mai mică dacă cererea trece de finalul piesei).
    pub fn seek(&mut self, position: Duration) -> Result<Duration, DecodeError> {
        let seeked = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: Time::from(position.as_secs_f64()),
                    track_id: Some(self.track_id),
                },
            )
            .map_err(|e| DecodeError::Seek(e.to_string()))?;
        self.decoder.reset();
        // Formatul se oprește la începutul pachetului care conține momentul
        // cerut; restul cadrelor până la el le aruncăm noi.
        let (actual, required) = match self.time_base {
            Some(tb) => (
                time_to_duration(tb.calc_time(seeked.actual_ts)),
                time_to_duration(tb.calc_time(seeked.required_ts)),
            ),
            None => (position, position),
        };
        let skip = required.saturating_sub(actual);
        self.skip_frames = (skip.as_secs_f64() * self.sample_rate as f64).round() as usize;
        Ok(required)
    }
}

fn time_to_duration(t: Time) -> Duration {
    Duration::from_secs(t.seconds) + Duration::from_secs_f64(t.frac)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// WAV PCM 16 biți; eșantionul i al canalului c = (i * 7 + c * 1000) % 20000 − 10000,
    /// ca fiecare poziție să aibă o valoare recognoscibilă.
    pub fn write_ramp_wav(path: &Path, rate: u32, channels: u16, frames: u32) {
        let mut data = Vec::new();
        for i in 0..frames {
            for c in 0..channels {
                let v = ((i * 7 + c as u32 * 1000) % 20_000) as i32 - 10_000;
                data.extend_from_slice(&(v as i16).to_le_bytes());
            }
        }
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&rate.to_le_bytes());
        wav.extend_from_slice(&(rate * 2 * channels as u32).to_le_bytes());
        wav.extend_from_slice(&(2 * channels).to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
        wav.extend_from_slice(&data);
        std::fs::write(path, wav).unwrap();
    }

    fn expected(i: u32, c: u32) -> f32 {
        let v = ((i * 7 + c * 1000) % 20_000) as i32 - 10_000;
        v as f32 / 32768.0
    }

    fn decode_all(d: &mut SourceDecoder) -> Vec<f32> {
        let mut out = vec![];
        while let Some(b) = d.next_block() {
            out.extend_from_slice(b.samples);
        }
        out
    }

    fn wav(dir: &tempfile::TempDir, rate: u32, ch: u16, frames: u32) -> PathBuf {
        let p = dir.path().join(format!("t{rate}_{ch}.wav"));
        write_ramp_wav(&p, rate, ch, frames);
        p
    }

    #[test]
    fn decodeaza_toate_cadrele_exact() {
        let dir = tempfile::tempdir().unwrap();
        let p = wav(&dir, 44_100, 2, 30_000);
        let mut d = SourceDecoder::open(&p).unwrap();
        assert_eq!(d.sample_rate(), 44_100);
        assert_eq!(d.channels(), 2);
        let dur = d.duration().unwrap().as_secs_f64();
        assert!((dur - 30_000.0 / 44_100.0).abs() < 1e-3, "{dur}");
        let s = decode_all(&mut d);
        assert_eq!(s.len(), 60_000, "nicio pierdere de eșantioane");
        for i in [0u32, 1, 12_345, 29_999] {
            assert!((s[i as usize * 2] - expected(i, 0)).abs() < 1e-6);
            assert!((s[i as usize * 2 + 1] - expected(i, 1)).abs() < 1e-6);
        }
    }

    #[test]
    fn mono_si_alta_rata() {
        let dir = tempfile::tempdir().unwrap();
        let p = wav(&dir, 22_050, 1, 5_000);
        let mut d = SourceDecoder::open(&p).unwrap();
        assert_eq!(d.sample_rate(), 22_050);
        let s = decode_all(&mut d);
        assert_eq!(d.channels(), 1);
        assert_eq!(s.len(), 5_000);
    }

    #[test]
    fn seek_precis_la_esantion() {
        let dir = tempfile::tempdir().unwrap();
        let p = wav(&dir, 48_000, 2, 96_000);
        let mut d = SourceDecoder::open(&p).unwrap();
        // 1,2345 s ≈ cadrul 59.256 (symphonia poate rotunji cu un cadru).
        let pos = d.seek(Duration::from_secs_f64(1.2345)).unwrap();
        let frame = (pos.as_secs_f64() * 48_000.0).round() as u32;
        assert!(frame.abs_diff(59_256) <= 1, "{frame}");
        // Esențial: primul eșantion livrat este EXACT cel de la poziția raportată.
        let first = d.next_block().unwrap().samples.to_vec();
        assert!(
            (first[0] - expected(frame, 0)).abs() < 1e-6,
            "primul eșantion după seek"
        );
        assert!((first[1] - expected(frame, 1)).abs() < 1e-6);
        // Și restul piesei e complet.
        let rest: usize = first.len() + decode_all(&mut d).len();
        assert_eq!(rest, (96_000 - frame as usize) * 2);
    }

    #[test]
    fn fisier_inexistent_sau_stricat() {
        assert!(matches!(
            SourceDecoder::open(Path::new("/nu/exista.mp3")),
            Err(DecodeError::Io(_))
        ));
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.mp3");
        std::fs::write(&p, b"nu e muzica").unwrap();
        assert!(SourceDecoder::open(&p).is_err());
    }
}
