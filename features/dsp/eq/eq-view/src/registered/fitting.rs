//! Control-side fitting on a log grid. Subtract each actual bell response
//! before choosing another band so nearby adjustments do not pile up.
use super::*;
use eq_dsp::analyzer::{AnalyzerSnapshot, fft::RealFft};
use eq_dsp::{PhaseMode, ProportionalQ, host};

pub(super) type Bell = (f64, f64, f64);
const POINTS: usize = 121;

pub(super) fn fit(mut target: Vec<(f64, f64)>, limit: usize) -> Vec<Bell> {
    let hz = target.iter().map(|p| p.0).collect::<Vec<_>>();
    let mut bands = Vec::new();
    for _ in 0..limit.min(eq::BANDS) {
        let Some(&(center, gain)) = target.iter().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())) else {
            break;
        };
        if gain.abs() < 0.6 {
            break;
        }
        let gain = gain.clamp(-18., 18.);
        let mut best = None;
        let mut error = target.iter().map(|p| p.1 * p.1).sum::<f64>();
        for q in [0.45, 0.8, 1.4, 2.5, 4., 7., 12., 22.] {
            let bell = host::CanonicalBandConfig {
                used: true,
                enabled: true,
                shape: 0,
                freq_hz: center,
                gain_db: gain,
                q: stage::band_q(q),
                ..Default::default()
            };
            let curve = host::response_db(&[bell], RATE, PhaseMode::ZeroLatency, ProportionalQ::from_index(0), 1., &hz);
            let residual = target.iter().zip(curve).map(|(&(f, v), db)| (f, v - db)).collect::<Vec<_>>();
            let score = residual.iter().map(|p| p.1 * p.1).sum::<f64>();
            if score < error {
                best = Some((q, residual));
                error = score;
            }
        }
        let Some((q, residual)) = best else { break };
        target = residual;
        bands.push((center, gain, q));
    }
    bands
}

pub(super) fn sketch(points: &[(f64, f64)]) -> Vec<Bell> {
    let mut db = [0.; POINTS];
    for &(x, y) in points {
        db[(x / 8.).round().clamp(0., 120.) as usize] = (135. - y) / 7.;
    }
    for pair in points.windows(2) {
        let [(a, y), (b, z)] = [pair[0], pair[1]];
        if a == b {
            continue;
        }
        for (i, v) in db.iter_mut().enumerate() {
            let t = (8. * i as f64 - a) / (b - a);
            if (0.0..=1.).contains(&t) {
                *v = (135. - y - t * (z - y)) / 7.;
            }
        }
    }
    fit(grid(POINTS).into_iter().zip(db).collect(), eq::BANDS)
}

fn level(hz: &[f32], db: &[f32], center: f32) -> Option<f64> {
    let lo = hz.partition_point(|&f| f < center / 1.122462);
    let hi = hz.partition_point(|&f| f <= center * 1.122462);
    let window = db.get(lo..hi)?;
    let sum = window
        .iter()
        .filter(|v| v.is_finite() && **v > -100.)
        .map(|&v| 10_f64.powf(f64::from(v) / 10.))
        .sum::<f64>();
    (sum > 0.).then(|| 10. * (sum / window.len() as f64).log10())
}

pub(super) fn difference(s: &AnalyzerSnapshot, amount: f64) -> Vec<(f64, f64)> {
    let mut curve = grid(POINTS)
        .into_iter()
        .filter_map(|hz| {
            let a = level(&s.freq_hz, &s.post_db, hz as f32)?;
            let b = level(&s.ext_freq_hz, &s.ext_db, hz as f32)?;
            Some((hz, b - a))
        })
        .collect::<Vec<_>>();
    let mean = curve.iter().map(|p| p.1).sum::<f64>() / curve.len().max(1) as f64;
    for (_, v) in &mut curve {
        *v = ((*v - mean) * amount).clamp(-12., 12.);
    }
    curve
}

/// Average windowed power across the reference, sampling at most 128
/// windows spread over the entire file. Read channels independently.
pub(super) fn reference(bytes: &[u8], tilt: f32) -> Result<(Vec<f32>, Vec<f32>), &'static str> {
    const N: usize = 8192;
    let mut wav = hound::WavReader::new(std::io::Cursor::new(bytes)).map_err(|_| "Invalid WAV")?;
    let spec = wav.spec();
    let channels = usize::from(spec.channels);
    let frames = wav.duration() as usize;
    if !(1..=8).contains(&channels) || frames < 256 || spec.sample_rate == 0 || !(1..=32).contains(&spec.bits_per_sample) {
        return Err("Unsupported WAV format or length");
    }
    let mut fft = RealFft::new(N);
    let mut power = vec![0.; fft.num_bins()];
    let mut sum = power.clone();
    let mut data = vec![0.; N * channels];
    let mut input = vec![0.; N];
    let windows = frames.div_ceil(N).min(128);
    let length = frames.min(N);
    let scale = 2_f32.powi(i32::from(spec.bits_per_sample) - 1);
    for w in 0..windows {
        let start = w * frames.saturating_sub(N) / (windows - 1).max(1);
        wav.seek(start as u32).map_err(|_| "Cannot seek WAV")?;
        for sample in &mut data[..length * channels] {
            let value = match spec.sample_format {
                hound::SampleFormat::Float => wav.samples::<f32>().next(),
                hound::SampleFormat::Int => wav.samples::<i32>().next().map(|v| v.map(|x| x as f32 / scale)),
            }
            .ok_or("Incomplete WAV")?
            .map_err(|_| "Unsupported WAV encoding")?;
            if !value.is_finite() {
                return Err("Invalid WAV sample");
            }
            *sample = value;
        }
        for channel in 0..channels {
            input.fill(0.);
            for (i, v) in input[..length].iter_mut().enumerate() {
                *v = data[i * channels + channel] * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / length as f32).cos());
            }
            fft.forward_sqr_mag(&mut input, &mut power);
            for (v, p) in sum.iter_mut().zip(&power) {
                *v += p;
            }
        }
    }
    let hz = (0..sum.len())
        .map(|i| i as f32 * spec.sample_rate as f32 / N as f32)
        .collect::<Vec<_>>();
    let norm = (windows * channels) as f32 * (length as f32 / 4.).powi(2);
    for (v, f) in sum.iter_mut().zip(&hz) {
        *v = 10. * (*v / norm).max(1e-16).log10() + tilt * (f.max(1.) / 1000.).log2();
    }
    Ok((hz, sum))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_finds_a_tone_even_when_the_channels_cancel() {
        let mut bytes = std::io::Cursor::new(Vec::new());
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 48000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::new(&mut bytes, spec).unwrap();
        for i in 0..16384 {
            let x = (16000. * (std::f32::consts::TAU * i as f32 / 32.).sin()) as i16;
            writer.write_sample(x).unwrap();
            writer.write_sample(-x).unwrap();
        }
        writer.finalize().unwrap();
        let (hz, db) = reference(bytes.get_ref(), 0.).unwrap();
        let peak = db.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        assert_eq!(hz[peak], 1500.);
        assert!(reference(b"invalid", 0.).is_err());
    }

    #[test]
    fn sketch_interpolates_sparse_strokes_and_fits_width() {
        let narrow = sketch(&[(304., 135.), (320., 93.), (336., 135.)]);
        let wide = sketch(&[(200., 135.), (320., 93.), (440., 135.)]);
        assert!(narrow[0].2 > wide[0].2);
        assert!((wide[0].0 - 200.).abs() < 1e-6);
        assert_eq!(wide[0].1, 6.);
        assert!(fit(vec![(100., -6.), (500., 6.)], 1).len() == 1);
    }
}
