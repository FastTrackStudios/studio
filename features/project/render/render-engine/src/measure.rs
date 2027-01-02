//! Measuring what was rendered: loudness by EBU R128 / ITU-R BS.1770-4
//! (`dsp-core`'s `LoudnessMeter`, the `ebur128` crate: gated integrated
//! loudness, short-term loudness once a second, loudness range, 4×
//! oversampled true peak), and the rest of [`Figures`]: sample peak, RMS,
//! crest, the stereo picture and a band spectrum.

use dsp_core::audio::loudness::LoudnessMeter;
use render::{Bands, Figures, Loudness, SILENCE};

/// Decibels of a power ratio, the floor for nothing.
fn power_db(power: f64) -> f64 {
    if power > 0.0 && power.is_finite() {
        (10.0 * power.log10()).max(SILENCE)
    } else {
        SILENCE
    }
}

/// Decibels of an amplitude, the floor for nothing.
fn amplitude_db(level: f64) -> f64 {
    power_db(level * level)
}

/// A reading, or the floor where there's nothing to read.
fn floored(lufs: f64) -> f64 {
    if lufs.is_finite() && lufs > SILENCE { lufs } else { SILENCE }
}

/// Left and right of interleaved stereo, as the meter reads them.
fn planar(samples: &[f32]) -> (Vec<f64>, Vec<f64>) {
    samples
        .as_chunks::<2>()
        .0
        .iter()
        .map(|frame| (f64::from(frame[0]), f64::from(frame[1])))
        .unzip()
}

/// The loudness of interleaved stereo at `rate`, and its short-term
/// readings, one a second.
fn loudness_and_short_term(samples: &[f32], rate: u32) -> (Loudness, Vec<f64>) {
    measure_until(samples, rate, || false).expect("uninterrupted measurement")
}

pub(crate) fn measure_until(samples: &[f32], rate: u32, cancel: impl Fn() -> bool) -> Result<(Loudness, Vec<f64>), String> {
    let mut meter = Meter::new(rate);
    for block in samples.chunks(rate as usize * 2) {
        if cancel() {
            return Err("settings changed".into());
        }
        meter.push(block);
    }
    Ok(meter.finish())
}

/// Measure a rendered point one second at a time. Keep the same block
/// boundaries as the analyser, even when the renderer uses other blocks.
pub(crate) struct Meter {
    meter: LoudnessMeter,
    second: usize,
    samples: Vec<f32>,
    peak: f32,
    short_term: Vec<f64>,
}

impl Meter {
    pub(crate) fn new(rate: u32) -> Self {
        let mut meter = LoudnessMeter::new();
        meter.update(f64::from(rate));
        Self {
            meter,
            second: rate as usize * 2,
            samples: Vec::with_capacity(rate as usize * 2),
            peak: 0.,
            short_term: Vec::new(),
        }
    }

    fn feed(&mut self) {
        let (left, right) = planar(&self.samples);
        self.meter.process(&left, &right);
        if self.samples.len() == self.second {
            self.short_term.push(floored(self.meter.short_term()));
        }
        self.samples.clear();
    }

    pub(crate) fn push(&mut self, mut samples: &[f32]) {
        self.peak = samples.iter().fold(self.peak, |m, s| m.max(s.abs()));
        while !samples.is_empty() {
            let (take, rest) = samples.split_at((self.second - self.samples.len()).min(samples.len()));
            self.samples.extend_from_slice(take);
            if self.samples.len() == self.second {
                self.feed();
            }
            samples = rest;
        }
    }

    pub(crate) fn finish(mut self) -> (Loudness, Vec<f64>) {
        if !self.samples.is_empty() {
            self.feed();
        }
        let loudness = Loudness {
            integrated_lufs: floored(self.meter.integrated()),
            short_term_max_lufs: self.short_term.iter().copied().fold(SILENCE, f64::max),
            range_lu: if self.meter.loudness_range().is_finite() {
                self.meter.loudness_range()
            } else {
                0.0
            },
            true_peak_dbtp: floored(self.meter.true_peak_dbtp()),
            peak_dbfs: amplitude_db(f64::from(self.peak)),
        };
        (loudness, self.short_term)
    }
}

/// What a file measures: its loudness and peaks.
#[must_use]
pub fn loudness(samples: &[f32], rate: u32) -> Loudness {
    loudness_and_short_term(samples, rate).0
}

/// A band-pass (RBJ, 0 dB at its centre) around `centre`, `q` wide: the
/// power of `mono` through it.
fn band_power(mono: &[f64], rate: u32, centre: f64, q: f64) -> f64 {
    let nyquist = f64::from(rate) / 2.0;
    if centre >= nyquist * 0.95 || mono.is_empty() {
        return 0.0;
    }
    let w = std::f64::consts::TAU * centre / f64::from(rate);
    let alpha = w.sin() / (2.0 * q);
    let a0 = 1.0 + alpha;
    let (b0, b2, a1, a2) = (alpha / a0, -alpha / a0, -2.0 * w.cos() / a0, (1.0 - alpha) / a0);
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    let mut sum = 0.0;
    for &x in mono {
        let y = b0 * x + b2 * x2 - a1 * y1 - a2 * y2;
        (x2, x1, y2, y1) = (x1, x, y1, y);
        sum += y * y;
    }
    sum / mono.len() as f64
}

/// dB per band of interleaved stereo, the mean of both sides' powers (a
/// wide sound's sides don't cancel, as they do in [`Figures::bands_db`]),
/// each band cut square at its edges: overlapping windows' spectra (Hann,
/// a third of a second) averaged, so a narrow change is read where it is.
pub(crate) fn both_sides(samples: &[f32], rate: u32, bands: Bands) -> Vec<f64> {
    let (left, right) = planar(samples);
    let size = (rate as usize / 3).next_power_of_two();
    let transform = realfft::RealFftPlanner::<f64>::new().plan_fft_forward(size);
    let window: Vec<f64> = (0..size)
        .map(|n| 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / size as f64).cos())
        .collect();
    let weight: f64 = window.iter().map(|w| w * w).sum();
    let mut powers = vec![0.0; size / 2 + 1];
    let (mut input, mut output) = (transform.make_input_vec(), transform.make_output_vec());
    let mut windows = 0_usize;
    for side in [&left, &right] {
        // Whole windows only: one half empty hears the cut as a click.
        for start in (0..=side.len().saturating_sub(size)).step_by(size / 2) {
            for (n, into) in input.iter_mut().enumerate() {
                *into = side.get(start + n).map_or(0.0, |s| s * window[n]);
            }
            transform.process(&mut input, &mut output).expect("the buffers are the plan's own");
            powers.iter_mut().zip(&output).for_each(|(sum, bin)| *sum += bin.norm_sqr());
            windows += 1;
        }
    }
    let scale = 2.0 / (weight * size as f64 * windows.max(1) as f64);
    let hz = f64::from(rate) / size as f64;
    let half = match bands {
        Bands::Octave => 2_f64.sqrt(),
        Bands::Third => 2_f64.powf(1.0 / 6.0),
    };
    let in_band = |centre: f64| -> f64 {
        let (low, high) = (centre / half / hz, centre * half / hz);
        // A bin is as wide as the step between bins: what of it is inside.
        (low as usize..powers.len().min(high as usize + 2))
            .map(|bin| {
                let at = bin as f64;
                powers[bin] * ((at + 0.5).min(high) - (at - 0.5).max(low)).max(0.0)
            })
            .sum()
    };
    bands
        .centres()
        .into_iter()
        .map(|centre| power_db(in_band(centre) * scale))
        .collect()
}

/// Everything [`Figures`] holds of interleaved stereo at `rate`.
#[must_use]
pub fn figures(samples: &[f32], rate: u32, bands: Bands) -> Figures {
    let frames = samples.len() / 2;
    let mut silence = Vec::new();
    let hz = f64::from(rate);
    let mut start = 0;
    for (i, pair) in samples.chunks_exact(2).enumerate() {
        if pair.iter().any(|s| s.abs() >= 0.000031622776) {
            if i - start >= (rate as usize).div_ceil(20) {
                silence.push(render::Span::new(start as f64 / hz, i as f64 / hz));
            }
            start = i + 1;
        }
    }
    if frames - start >= (rate as usize).div_ceil(20) {
        silence.push(render::Span::new(start as f64 / hz, frames as f64 / hz));
    }
    if frames == 0 || samples.iter().all(|s| *s == 0.0) {
        return Figures {
            silence,
            ..Figures::silent(bands)
        };
    }
    let (loudness, short_term_lufs) = loudness_and_short_term(samples, rate);
    let (left, right) = planar(samples);
    let (mut ll, mut rr, mut lr, mut mid, mut side) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (l, r) in left.iter().zip(&right) {
        ll += l * l;
        rr += r * r;
        lr += l * r;
        mid += ((l + r) / 2.0).powi(2);
        side += ((l - r) / 2.0).powi(2);
    }
    let n = frames as f64;
    let rms_dbfs = power_db((ll + rr) / (2.0 * n));
    let mono: Vec<f64> = left.iter().zip(&right).map(|(l, r)| (l + r) / 2.0).collect();
    let q = match bands {
        Bands::Octave => std::f64::consts::SQRT_2,
        Bands::Third => 4.318,
    };
    Figures {
        dc: [left.iter().sum::<f64>() / n, right.iter().sum::<f64>() / n],
        clipped_samples: samples.iter().filter(|s| s.abs() >= 1.).count() as i64,
        silence,
        crest_db: loudness.peak_dbfs - rms_dbfs,
        loudness,
        short_term_lufs,
        rms_dbfs,
        bands_db: bands
            .centres()
            .into_iter()
            .map(|centre| power_db(band_power(&mono, rate, centre, q)))
            .collect(),
        correlation: if ll > 0.0 && rr > 0.0 { lr / (ll * rr).sqrt() } else { 0.0 },
        width: if mid > 0.0 { (side / mid).sqrt() } else { 0.0 },
        balance_db: if ll > 0.0 && rr > 0.0 { 10.0 * (ll / rr).log10() } else { 0.0 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// A stereo sine of `hz` at `peak` on both sides, `seconds` long.
    fn sine(hz: f64, peak: f64, seconds: f64) -> Vec<f32> {
        (0..(seconds * f64::from(RATE)) as usize)
            .flat_map(|n| {
                let s = (peak * (std::f64::consts::TAU * hz * n as f64 / f64::from(RATE)).sin()) as f32;
                [s, s]
            })
            .collect()
    }

    /// EBU Tech 3341's first case: a 1 kHz stereo sine at −23 dBFS reads
    /// −23.0 LUFS (±0.1), momentary, short-term and integrated.
    #[test]
    fn a_minus_23_dbfs_1_khz_sine_is_minus_23_lufs() {
        let figures = figures(&sine(1000.0, 10_f64.powf(-23.0 / 20.0), 20.0), RATE, Bands::Octave);
        assert!((figures.loudness.integrated_lufs + 23.0).abs() <= 0.1, "{:?}", figures.loudness);
        assert!((figures.loudness.short_term_max_lufs + 23.0).abs() <= 0.1);
        assert!(figures.loudness.range_lu.abs() <= 0.1, "a steady tone has no range");
        assert!(
            (figures.rms_dbfs + 26.0103).abs() < 0.01,
            "RMS is the peak less 3 dB: {}",
            figures.rms_dbfs
        );
        assert!((figures.correlation - 1.0).abs() < 1e-9 && figures.width < 1e-9 && figures.balance_db.abs() < 1e-9);
        let loudest = figures
            .bands_db
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap();
        assert_eq!(Bands::Octave.centres()[loudest], 1000.0, "the 1 kHz octave holds it");
    }

    /// A full-scale square's samples are all ±1 (0 dBFS), but between them
    /// the waveform overshoots: its true peak is above 0 dBTP.
    #[test]
    fn a_full_scale_square_peaks_at_0_dbfs_and_over_it_true() {
        let square: Vec<f32> = (0..RATE as usize * 2)
            .flat_map(|n| {
                let s = if (n / 24) % 2 == 0 { 1.0 } else { -1.0 };
                [s, s]
            })
            .collect();
        let loudness = loudness(&square, RATE);
        assert_eq!(loudness.peak_dbfs, 0.0);
        assert!(loudness.true_peak_dbtp > 0.3, "{loudness:?}");
    }

    /// A tone is in its own band at its own level, and in no other.
    #[test]
    fn a_tone_is_in_its_third_alone_at_its_level() {
        let tone = sine(1000.0, 0.5, 4.0);
        let thirds = both_sides(&tone, RATE, Bands::Third);
        let centres = Bands::Third.centres();
        for (hz, db) in centres.iter().zip(&thirds) {
            if (hz - 1000.0).abs() < 1.0 {
                assert!((db + 9.03).abs() < 0.6, "{hz}: {db}");
            } else {
                assert!(*db < -60.0, "{hz}: {db}");
            }
        }
        // One side alone is half the power; upside down on the other, all of it.
        let one: Vec<f32> = tone.chunks_exact(2).flat_map(|f| [f[0], 0.0]).collect();
        let wide: Vec<f32> = tone.chunks_exact(2).flat_map(|f| [f[0], -f[0]]).collect();
        let at = centres.iter().position(|hz| (hz - 1000.0).abs() < 1.0).unwrap();
        assert!((both_sides(&one, RATE, Bands::Third)[at] - thirds[at] + 3.01).abs() < 0.01);
        assert!((both_sides(&wide, RATE, Bands::Third)[at] - thirds[at]).abs() < 0.01);
    }

    #[test]
    fn the_same_samples_measure_the_same_and_silence_measures_the_floor() {
        let noise: Vec<f32> = (0..RATE as u64 * 4)
            .scan(0x2545_f491_u64, |s, _| {
                *s ^= *s << 13;
                *s ^= *s >> 7;
                *s ^= *s << 17;
                Some((*s >> 40) as f32 / (1u64 << 23) as f32 - 1.0)
            })
            .map(|s| s * 0.25)
            .collect();
        assert_eq!(figures(&noise, RATE, Bands::Third), figures(&noise, RATE, Bands::Third));
        // The floor, and all of it said to be a silent stretch.
        let silence = figures(&vec![0.0; 9600], RATE, Bands::Third);
        assert_eq!(
            silence,
            Figures {
                silence: vec![render::Span::new(0.0, 4800.0 / f64::from(RATE))],
                ..Figures::silent(Bands::Third)
            }
        );
    }
}

/// Average octave powers from up to 64 evenly distributed stereo windows.
/// Bound work and scratch space even for a full side of an album.
pub(crate) fn spectrum(samples: &[f32], rate: u32) -> Vec<f64> {
    let frames = samples.len() / 2;
    let size = frames.min(4096);
    if size == 0 {
        return vec![];
    }
    let windows = frames.div_ceil(size).min(64);
    let mut total = vec![0.; 10];
    let mut channel = vec![0.; size];
    for i in 0..windows {
        let start = i * (frames - size) / (windows - 1).max(1);
        for side in 0..2 {
            for (j, v) in channel.iter_mut().enumerate() {
                *v = f64::from(samples[(start + j) * 2 + side]);
            }
            for (p, hz) in total.iter_mut().zip(Bands::Octave.centres()) {
                *p += band_power(&channel, rate, hz, std::f64::consts::SQRT_2);
            }
        }
    }
    total.into_iter().map(|p| power_db(p / (windows * 2) as f64)).collect()
}
