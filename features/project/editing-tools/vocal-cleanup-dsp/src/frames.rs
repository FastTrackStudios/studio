//! The part read once, in 5 ms frames: how loud, how bright, how noisy and
//! how pitched each one is.

use crate::spectrum::Spectrum;

/// A frame's length, seconds.
pub(crate) const HOP: f64 = 0.005;
/// Nothing is quieter than this.
pub(crate) const FLOOR_DB: f64 = -120.0;

/// Power as decibels.
pub(crate) fn power_db(power: f64) -> f64 {
    (10.0 * power.max(1e-12).log10()).max(FLOOR_DB)
}

/// A second-order filter, a sample at a time.
pub(crate) struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn new(rate: f64, hz: f64, high: bool) -> Self {
        let w = std::f64::consts::TAU * (hz / rate).min(0.45);
        let (alpha, cos) = (w.sin() * std::f64::consts::FRAC_1_SQRT_2, w.cos());
        let side = if high { (1.0 + cos) / 2.0 } else { (1.0 - cos) / 2.0 };
        let a0 = 1.0 + alpha;
        Self {
            b: [side / a0, if high { -2.0 * side / a0 } else { 2.0 * side / a0 }, side / a0],
            a: [-2.0 * cos / a0, (1.0 - alpha) / a0],
            z: [0.0; 2],
        }
    }

    pub(crate) fn low_pass(rate: f64, hz: f64) -> Self {
        Self::new(rate, hz, false)
    }

    pub(crate) fn high_pass(rate: f64, hz: f64) -> Self {
        Self::new(rate, hz, true)
    }

    pub(crate) fn step(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// A frame's length in samples.
pub(crate) fn hop(rate: f64) -> usize {
    ((rate * HOP).round() as usize).max(1)
}

/// The level of every frame, dB (RMS, rumble under 70 Hz left out).
pub(crate) fn levels(samples: &[f32], rate: f64) -> Vec<f64> {
    let mut rumble = Biquad::high_pass(rate, 70.0);
    // An offset is not a thump at the first sample.
    let first = samples.first().map_or(0.0, |s| clean(*s));
    samples
        .chunks(hop(rate))
        .map(|frame| {
            let sum: f64 = frame.iter().map(|s| rumble.step(clean(*s) - first).powi(2)).sum();
            power_db(sum / frame.len() as f64)
        })
        .collect()
}

/// A sample that is a number.
pub(crate) fn clean(sample: f32) -> f64 {
    if sample.is_finite() { f64::from(sample) } else { 0.0 }
}

/// What one frame sounds like.
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    /// The middle of its spectrum's magnitude, Hz.
    pub centroid: f64,
    /// 0 a tone, 1 white noise: 200 Hz to 10 kHz, a third of an octave at a time.
    pub flat: f64,
    /// 0 no pitch, 1 the same wave over and over.
    pub pitched: f64,
    /// Level over 4 kHz against the level under 1 kHz, dB.
    pub bright: f64,
}

/// Reads frames' looks; every buffer is made once.
pub(crate) struct Looker {
    rate: f64,
    spectrum: Spectrum,
    a: Vec<f32>,
    b: Vec<f32>,
    /// The part under 1.2 kHz at about 6 kHz, for the pitch.
    slow: Vec<f32>,
    every: usize,
}

impl Looker {
    pub(crate) fn new(samples: &[f32], rate: f64) -> Self {
        let size = ((rate * 0.02) as usize).next_power_of_two().max(16);
        let spectrum = Spectrum::new(size);
        let bins = spectrum.bins();
        let every = ((rate / 6000.0) as usize).max(1);
        let (mut one, mut two) = (Biquad::low_pass(rate, 1200.0), Biquad::low_pass(rate, 1200.0));
        let mut rumble = Biquad::high_pass(rate, 70.0);
        let mut slow = Vec::with_capacity(samples.len() / every + 1);
        for (i, s) in samples.iter().enumerate() {
            let y = two.step(one.step(rumble.step(clean(*s))));
            if i % every == 0 {
                slow.push(y as f32);
            }
        }
        Self {
            rate,
            spectrum,
            a: vec![0.0; bins],
            b: vec![0.0; bins],
            slow,
            every,
        }
    }

    /// The looks of `frame` and the one after it.
    pub(crate) fn two(&mut self, samples: &[f32], frame: usize) -> [Look; 2] {
        let hop = hop(self.rate) as isize;
        let start = |f: usize| f as isize * hop + hop / 2 - self.spectrum.bins() as isize;
        let (a, b) = (start(frame), start(frame + 1));
        self.spectrum.pair(samples, a, b, &mut self.a, &mut self.b);
        let mut looks = [self.look(&self.a), self.look(&self.b)];
        looks[0].pitched = self.pitched(frame);
        looks[1].pitched = self.pitched(frame + 1);
        looks
    }

    fn look(&self, power: &[f32]) -> Look {
        let hz = self.rate / (2 * power.len()) as f64;
        let bin = |f: f64| ((f / hz).round() as usize).min(power.len());
        let sum = |from: f64, to: f64| power[bin(from)..bin(to).max(bin(from))].iter().map(|p| f64::from(*p)).sum::<f64>();
        let (mut weighted, mut all) = (0.0, 0.0);
        for (k, p) in power.iter().enumerate().take(bin(12_000.0)).skip(bin(100.0)) {
            let m = f64::from(p.sqrt());
            weighted += m * k as f64 * hz;
            all += m;
        }
        let (mut logs, mut mean, mut count) = (0.0, 0.0, 0.0);
        let mut from = 200.0;
        while from < 10_000.0_f64.min(self.rate * 0.4) {
            let to = from * 1.26;
            let (lo, hi) = (bin(from), bin(to));
            if hi > lo {
                let band = sum(from, to) / (hi - lo) as f64 + 1e-14;
                logs += band.ln();
                mean += band;
                count += 1.0;
            }
            from = to;
        }
        Look {
            centroid: if all > 0.0 { weighted / all } else { 0.0 },
            flat: if mean > 0.0 { (logs / count).exp() / (mean / count) } else { 0.0 },
            pitched: 0.0,
            bright: power_db(sum(4_000.0, 12_000.0)) - power_db(sum(100.0, 1_000.0)),
        }
    }

    /// How well 30 ms around `frame` repeats at any pitch from 70 to 900 Hz.
    fn pitched(&self, frame: usize) -> f64 {
        let rate = self.rate / self.every as f64;
        let (long, short, width) = ((rate / 70.0) as usize, (rate / 900.0) as usize, (rate * 0.02) as usize);
        let middle = (frame * hop(self.rate) + hop(self.rate) / 2) / self.every;
        let start = middle.saturating_sub((width + long) / 2);
        let Some(piece) = self.slow.get(start..start + width + long) else {
            return 0.0;
        };
        let head = &piece[..width];
        let own = dot(head, head);
        if own < 1e-12 {
            return 0.0;
        }
        let mut best = 0.0_f32;
        let mut dipped = false;
        for lag in 1..long {
            let tail = &piece[lag..lag + width];
            let r = dot(head, tail) / (own * dot(tail, tail)).sqrt().max(1e-12);
            // Only past the first dip: every slow wave is like itself a moment later.
            dipped |= r < 0.4;
            if dipped && lag >= short {
                best = best.max(r);
            }
        }
        f64::from(best.clamp(0.0, 1.0))
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0.0_f32; 8];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for ((l, x), y) in lanes.iter_mut().zip(x).zip(y) {
            *l += x * y;
        }
    }
    lanes.iter().sum()
}

/// Every frame's level and look, for tuning by eye.
#[doc(hidden)]
#[must_use]
pub fn table(samples: &[f32], rate: f64) -> Vec<(f64, Look)> {
    let levels = levels(samples, rate);
    let mut looker = Looker::new(samples, rate);
    let mut out = Vec::with_capacity(levels.len() + 1);
    for f in (0..levels.len()).step_by(2) {
        let [a, b] = looker.two(samples, f);
        out.push((levels[f], a));
        if let Some(level) = levels.get(f + 1) {
            out.push((*level, b));
        }
    }
    out
}
