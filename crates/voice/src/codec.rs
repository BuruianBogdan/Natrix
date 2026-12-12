//! Opus, configurat pentru voce: cadre de 20 ms, mono, 48 kHz.

use natrix_protocol::voice::{VOICE_FRAME, VOICE_RATE};
use opus::{Application, Bitrate, Channels, Decoder, Encoder};

/// Câți biți pe secundă trimitem cât vorbim (implicit).
pub const DEFAULT_BITRATE: i32 = 28_000;
/// Limitele acceptate: sub 24 kb/s FEC-ul strică vocea, peste 32 nu se aude diferența.
const BITRATE_RANGE: std::ops::RangeInclusive<i32> = 24_000..=32_000;

pub struct VoiceEncoder {
    inner: Encoder,
}

impl VoiceEncoder {
    pub fn new(bitrate: i32) -> Result<Self, String> {
        let build = || -> opus::Result<Encoder> {
            let mut e = Encoder::new(VOICE_RATE, Channels::Mono, Application::Voip)?;
            let bitrate = bitrate.clamp(*BITRATE_RANGE.start(), *BITRATE_RANGE.end());
            e.set_bitrate(Bitrate::Bits(bitrate))?;
            // FEC in-band: fiecare pachet poartă și o copie mică a cadrului
            // dinainte. Opus o include doar dacă i se spune că se pierd pachete.
            e.set_inband_fec(true)?;
            e.set_packet_loss_perc(10)?;
            // DTX: în liniște, encoderul aproape că nu mai produce pachete.
            e.set_dtx(true)?;
            // Compromis CPU/calitate (0–10); peste 5 nu se aude la voce.
            e.set_complexity(5)?;
            Ok(e)
        };
        build()
            .map(|inner| Self { inner })
            .map_err(|e| format!("encoderul Opus: {e}"))
    }

    /// Codează 20 ms. Întoarce lungimea scrisă, sau `None` dacă nu e nimic de
    /// trimis (DTX: un pachet de 1–2 octeți înseamnă „liniște").
    pub fn encode(&mut self, pcm: &[f32], out: &mut [u8]) -> Option<usize> {
        debug_assert_eq!(pcm.len(), VOICE_FRAME);
        match self.inner.encode_float(pcm, out) {
            Ok(n) if n > 2 => Some(n),
            Ok(_) => None,
            Err(e) => {
                tracing::warn!("codare Opus: {e}");
                None
            }
        }
    }

    /// Uită fraza dinainte (la începutul uneia noi).
    pub fn reset(&mut self) {
        let _ = self.inner.reset_state();
    }
}

/// Un decodor per vorbitor: Opus ține minte ce s-a auzit înainte.
pub struct VoiceDecoder {
    inner: Decoder,
}

impl VoiceDecoder {
    pub fn new() -> Result<Self, String> {
        Decoder::new(VOICE_RATE, Channels::Mono)
            .map(|inner| Self { inner })
            .map_err(|e| format!("decodorul Opus: {e}"))
    }

    /// Decodează un pachet sosit. Un pachet stricat se ascunde ca unul pierdut.
    pub fn decode(&mut self, packet: &[u8], out: &mut [f32; VOICE_FRAME]) {
        self.run(packet, out, false);
    }

    /// Reface cadrul pierdut din copia FEC aflată în pachetul următor.
    pub fn decode_fec(&mut self, next_packet: &[u8], out: &mut [f32; VOICE_FRAME]) {
        self.run(next_packet, out, true);
    }

    /// Ascunde un cadru pierdut (PLC): Opus prelungește sunetul, tot mai încet.
    pub fn conceal(&mut self, out: &mut [f32; VOICE_FRAME]) {
        // Pachet gol = „n-a sosit nimic".
        match self.inner.decode_float(&[], out, false) {
            Ok(n) => out[n..].fill(0.0),
            Err(_) => out.fill(0.0),
        }
    }

    fn run(&mut self, packet: &[u8], out: &mut [f32; VOICE_FRAME], fec: bool) {
        match self.inner.decode_float(packet, out, fec) {
            Ok(n) => out[n..].fill(0.0),
            Err(e) => {
                tracing::debug!("pachet Opus stricat: {e}");
                self.conceal(out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O „vocală": fundamentală de 150 Hz cu armonice, modulată ca silabele.
    fn voice(i: usize) -> f32 {
        let t = i as f32 / VOICE_RATE as f32;
        let w = |f: f32| (t * f * std::f32::consts::TAU).sin();
        let syllable = 0.6 + 0.4 * w(4.0);
        (w(150.0) + 0.6 * w(300.0) + 0.4 * w(750.0) + 0.2 * w(1_500.0)) * 0.15 * syllable
    }

    fn frame(n: usize) -> Vec<f32> {
        (n * VOICE_FRAME..(n + 1) * VOICE_FRAME)
            .map(voice)
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// Cea mai bună corelație între semnal și original, căutând întârzierea codecului.
    fn correlation(original: &[f32], decoded: &[f32]) -> f32 {
        (0..960)
            .map(|lag| {
                let d = &decoded[lag..];
                let o = &original[..d.len()];
                let dot: f32 = o.iter().zip(d).map(|(a, b)| a * b).sum();
                dot / (rms(o) * rms(d) * d.len() as f32 + 1e-9)
            })
            .fold(0.0, f32::max)
    }

    #[test]
    fn codare_si_decodare_pastreaza_vocea() {
        let mut enc = VoiceEncoder::new(DEFAULT_BITRATE).unwrap();
        let mut dec = VoiceDecoder::new().unwrap();
        let (mut original, mut decoded, mut bytes) = (vec![], vec![], 0);
        for n in 0..100 {
            let pcm = frame(n);
            let mut buf = [0u8; 500];
            let len = enc.encode(&pcm, &mut buf).expect("vocea nu e liniște");
            bytes += len;
            let mut out = [0.0; VOICE_FRAME];
            dec.decode(&buf[..len], &mut out);
            original.extend(pcm);
            decoded.extend(out);
        }
        let c = correlation(&original[9_600..], &decoded[9_600..]);
        // Opus la 28 kb/s păstrează sunetul, nu forma exactă a undei (filtrul
        // trece-sus îi mută faza la frecvențe joase), deci nu cerem 1,0.
        assert!(c > 0.8, "corelație {c:.3}");
        let kbps = bytes as f32 * 8.0 / 2.0 / 1_000.0;
        assert!((15.0..=34.0).contains(&kbps), "{kbps:.1} kb/s");
    }

    #[test]
    fn fec_reface_mai_bine_decat_plc() {
        // Pierdem câte un cadru și comparăm cu decodarea completă.
        let mut enc = VoiceEncoder::new(DEFAULT_BITRATE).unwrap();
        let packets: Vec<Vec<u8>> = (0..60)
            .map(|n| {
                let mut buf = [0u8; 500];
                let len = enc.encode(&frame(n), &mut buf).unwrap();
                buf[..len].to_vec()
            })
            .collect();
        let error = |use_fec: bool| {
            let (mut full, mut lossy) =
                (VoiceDecoder::new().unwrap(), VoiceDecoder::new().unwrap());
            let mut sum = 0.0;
            for n in 0..59 {
                let (mut a, mut b) = ([0.0; VOICE_FRAME], [0.0; VOICE_FRAME]);
                full.decode(&packets[n], &mut a);
                if n % 10 == 9 {
                    if use_fec {
                        lossy.decode_fec(&packets[n + 1], &mut b);
                    } else {
                        lossy.conceal(&mut b);
                    }
                    let diff: Vec<f32> = a.iter().zip(&b).map(|(x, y)| x - y).collect();
                    sum += rms(&diff) / rms(&a);
                } else {
                    lossy.decode(&packets[n], &mut b);
                }
            }
            sum / 5.0
        };
        let (fec, plc) = (error(true), error(false));
        eprintln!("eroare la cadrul pierdut: FEC {fec:.2}, PLC {plc:.2}");
        assert!(fec < plc, "FEC {fec:.2} ar trebui să fie sub PLC {plc:.2}");
    }

    #[test]
    fn dtx_nu_trimite_aproape_nimic_in_liniste() {
        let mut enc = VoiceEncoder::new(DEFAULT_BITRATE).unwrap();
        let silence = [0.0; VOICE_FRAME];
        let sent = (0..200)
            .filter(|_| enc.encode(&silence, &mut [0u8; 500]).is_some())
            .count();
        assert!(sent < 40, "{sent} pachete din 200");
    }

    #[test]
    fn dtx_nu_taie_vocea() {
        // Silabele (nivel variabil) trec toate; un ton perfect constant e
        // considerat zgomot de fond și oprit. De aceea microfoanele false din
        // teste „vorbesc" în silabe.
        let mut enc = VoiceEncoder::new(DEFAULT_BITRATE).unwrap();
        let sent = (0..500)
            .filter(|&n| enc.encode(&frame(n), &mut [0u8; 500]).is_some())
            .count();
        assert!(sent >= 495, "{sent} din 500 de cadre");
        let mut enc = VoiceEncoder::new(DEFAULT_BITRATE).unwrap();
        let constant = (0..500)
            .filter(|&n| {
                let pcm: Vec<f32> = (n * VOICE_FRAME..(n + 1) * VOICE_FRAME)
                    .map(|i| (i as f32 / 48_000.0 * 400.0 * std::f32::consts::TAU).sin() * 0.2)
                    .collect();
                enc.encode(&pcm, &mut [0u8; 500]).is_some()
            })
            .count();
        eprintln!("DTX: {sent}/500 cadre de voce, {constant}/500 cadre de ton constant");
    }

    #[test]
    fn pachetul_stricat_nu_opreste_decodorul() {
        let mut dec = VoiceDecoder::new().unwrap();
        let mut out = [1.0; VOICE_FRAME];
        dec.decode(&[0xFF, 0xFF, 0xFF, 0x01, 0x02], &mut out);
        assert!(out.iter().all(|x| x.is_finite()));
    }
}
