//! Conversia de rată pentru voce (mono): microfonul → 48 kHz și
//! 48 kHz → placa de sunet. Dacă ratele sunt egale, doar copiază.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Async, FixedAsync, Resampler as _, SincInterpolationParameters, SincInterpolationType,
    WindowFunction,
};

pub struct Resampler {
    inner: Option<Async<f32>>,
    input: Vec<f32>,
    output: Vec<f32>,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Result<Self, String> {
        if from == to {
            return Ok(Self {
                inner: None,
                input: vec![],
                output: vec![],
            });
        }
        // Aceleași setări ca la muzică (vezi `native/feeder.rs`), în blocuri
        // de 10 ms, ca să nu adăugăm întârziere.
        let params = SincInterpolationParameters::new(64, WindowFunction::BlackmanHarris2)
            .f_cutoff(0.925)
            .oversampling_factor(128)
            .interpolation(SincInterpolationType::Linear);
        let chunk = (from / 100) as usize;
        let ratio = f64::from(to) / f64::from(from);
        let inner = Async::new_sinc(ratio, 1.1, &params, chunk, 1, FixedAsync::Input)
            .map_err(|e| format!("resampler-ul de voce: {e}"))?;
        Ok(Self {
            output: vec![0.0; inner.output_frames_max()],
            input: Vec::with_capacity(chunk * 8),
            inner: Some(inner),
        })
    }

    /// Adaugă `samples`; ce iese se pune la coada lui `out`.
    pub fn process(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        let Some(r) = &mut self.inner else {
            out.extend_from_slice(samples);
            return;
        };
        self.input.extend_from_slice(samples);
        let mut used = 0;
        while self.input.len() - used >= r.input_frames_next() {
            let n = r.input_frames_next();
            let max = self.output.len();
            let input = InterleavedSlice::new(&self.input[used..used + n], 1, n);
            let output = InterleavedSlice::new_mut(&mut self.output[..], 1, max);
            let (Ok(input), Ok(mut output)) = (input, output) else {
                break;
            };
            match r.process_into_buffer(&input, &mut output, None) {
                Ok((taken, made)) => {
                    used += taken;
                    out.extend_from_slice(&self.output[..made]);
                }
                Err(e) => {
                    tracing::warn!("resampling voce: {e}");
                    used += n;
                }
            }
        }
        self.input.drain(..used);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pastreaza_durata_si_nivelul() {
        for (from, to) in [
            (48_000, 48_000),
            (44_100, 48_000),
            (16_000, 48_000),
            (48_000, 44_100),
        ] {
            let mut r = Resampler::new(from, to).unwrap();
            let input: Vec<f32> = (0..from)
                .map(|i| (i as f32 / from as f32 * 440.0 * std::f32::consts::TAU).sin() * 0.5)
                .collect();
            let mut out = vec![];
            // Bucăți inegale, ca de la o placă de sunet.
            for piece in input.chunks(333) {
                r.process(piece, &mut out);
            }
            let missing = to as i64 - out.len() as i64;
            assert!(
                (0..=to as i64 / 50).contains(&missing),
                "{from}→{to}: lipsesc {missing}"
            );
            let peak = out[to as usize / 10..]
                .iter()
                .fold(0.0f32, |m, x| m.max(x.abs()));
            assert!((peak - 0.5).abs() < 0.02, "{from}→{to}: vârf {peak}");
        }
    }
}
