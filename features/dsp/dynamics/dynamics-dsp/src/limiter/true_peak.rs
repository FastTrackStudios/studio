//! The true-peak stage: what a converter draws between the samples stays
//! under the ceiling too.
//!
//! It runs after the ceiling stage, on the sound as it will be played, so no
//! later clip can raise a new peak. A detector reads the curve through the
//! samples at eight points each ([`TAPS`] long, a Kaiser window); a gain
//! that has eased down before the peak arrives takes off what is over, and
//! recovers with the limiter's release. That needs [`LATENCY`] frames of
//! look-ahead: under a millisecond at 48 kHz. A sound that never passes the
//! ceiling between its samples comes out delayed and otherwise untouched.

use std::f64::consts::PI;

use wide::f32x8;

/// How long the detector's curve is, in samples.
const TAPS: usize = 64;
const HALF: usize = TAPS / 2;
/// Points read per sample, the sample itself first.
const POINTS: usize = 8;
/// Taps added up side by side.
const SUMS: usize = 4;
/// How long the gain takes to come down, in frames.
const RAMP: usize = 16;
/// How long a peak holds the gain: until every sample that draws it played.
const HOLD: usize = RAMP + HALF + 1;
/// What the detector may miss, dB: a peak between two of its points, and the
/// last octave below half the rate, where a curve this short falls off.
const MARGIN_DB: f64 = 0.25;
/// The Kaiser window's shape. Low: the curve stays true as near to half the
/// rate as this length allows.
const FLATNESS: f64 = 2.5;

/// How many frames the stage delays the sound by.
pub const LATENCY: usize = HALF + RAMP - 1;

/// One channel of the stage. The ceiling is 1.
pub(super) struct TruePeak {
    /// Each tap's share of each point, [`SUMS`] taps together.
    curve: [[f32x8; SUMS]; TAPS / SUMS],
    /// The gain ramp's weights.
    ramp: [f64; RAMP],
    /// The highest sample that can't raise a point to the ceiling.
    harmless: f32,
    ceiling: f64,
    /// The last [`TAPS`] samples, twice, so they are always in a row.
    heard: [f32; 2 * TAPS],
    /// Frames until the last sample that wasn't harmless leaves the curve.
    loud: usize,
    delay: [f64; LATENCY],
    /// The gain each of the last frames asked for.
    wanted: [f64; HOLD],
    /// The lowest of them.
    held: f64,
    envelope: f64,
    /// The envelope's last [`RAMP`] values, twice, as `heard`.
    gains: [f64; 2 * RAMP],
    /// Frames until the stage is back at rest: a gain of exactly 1.
    busy: usize,
    clock: usize,
}

/// The modified Bessel function of order 0, for the Kaiser window.
fn bessel(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..40 {
        term *= (x / (2.0 * f64::from(k))).powi(2);
        sum += term;
    }
    sum
}

/// The curve at `fraction` between the two samples in the middle.
fn point(fraction: f64) -> [f64; TAPS] {
    let taps: [f64; TAPS] = std::array::from_fn(|tap| {
        let at = tap as f64 - (HALF - 1) as f64 - fraction;
        let sinc = if at == 0.0 { 1.0 } else { (PI * at).sin() / (PI * at) };
        sinc * bessel(FLATNESS * (1.0 - (at / HALF as f64).powi(2)).max(0.0).sqrt())
    });
    let sum: f64 = taps.iter().sum();
    taps.map(|tap| tap / sum)
}

impl TruePeak {
    pub(super) fn new() -> TruePeak {
        let points: [[f64; TAPS]; POINTS] = std::array::from_fn(|n| point(n as f64 / POINTS as f64));
        let ceiling = super::gain(-MARGIN_DB);
        let reach = points
            .iter()
            .map(|taps| taps.iter().map(|tap| tap.abs()).sum::<f64>())
            .fold(1.0, f64::max);
        // A raised cosine: the gain starts and ends its way gently.
        let ramp: [f64; RAMP] = std::array::from_fn(|n| 1.0 - (2.0 * PI * (n as f64 + 0.5) / RAMP as f64).cos());
        TruePeak {
            curve: std::array::from_fn(|k| {
                std::array::from_fn(|sum| f32x8::new(std::array::from_fn(|n| points[n][k * SUMS + sum] as f32)))
            }),
            ramp: ramp.map(|weight| weight / RAMP as f64),
            harmless: (ceiling / reach) as f32,
            ceiling,
            heard: [0.0; 2 * TAPS],
            loud: 0,
            delay: [0.0; LATENCY],
            wanted: [1.0; HOLD],
            held: 1.0,
            envelope: 1.0,
            gains: [1.0; 2 * RAMP],
            busy: 0,
            clock: 0,
        }
    }

    pub(super) fn reset(&mut self) {
        self.heard = [0.0; 2 * TAPS];
        self.loud = 0;
        self.delay = [0.0; LATENCY];
        self.wanted = [1.0; HOLD];
        self.held = 1.0;
        self.envelope = 1.0;
        self.gains = [1.0; 2 * RAMP];
        self.busy = 0;
        self.clock = 0;
    }

    /// The highest point of the curve between the two samples in the middle
    /// of the last [`TAPS`].
    #[inline]
    fn peak(&self) -> f64 {
        let first = self.clock % TAPS + 1;
        // Four sums side by side: one alone would wait for itself at every tap.
        let mut sums = [f32x8::ZERO; SUMS];
        let heard = &self.heard[first..first + TAPS];
        for (samples, taps) in heard.chunks_exact(SUMS).zip(&self.curve) {
            for ((sum, tap), sample) in sums.iter_mut().zip(taps).zip(samples) {
                *sum += *tap * f32x8::splat(*sample);
            }
        }
        let [a, b, c, d] = sums;
        let points = ((a + b) + (c + d)).abs().to_array();
        let peak = points.iter().fold(0.0_f32, |peak, point| peak.max(*point));
        f64::from(peak)
    }

    /// The gain for the frame leaving the delay.
    #[inline]
    fn gain(&mut self, wanted: f64, release_coeff: f64) -> f64 {
        if wanted < 1.0 {
            self.busy = HOLD + RAMP;
        }
        let gone = std::mem::replace(&mut self.wanted[self.clock % HOLD], wanted);
        if wanted <= self.held {
            self.held = wanted;
        } else if gone <= self.held {
            // The lowest just left: find the next.
            self.held = self.wanted.iter().fold(1.0_f64, |least, gain| least.min(*gain));
        }
        if self.busy == 0 {
            return 1.0;
        }
        let recovered = (self.envelope - 1.0).mul_add(release_coeff, 1.0);
        self.envelope = recovered.min(self.held);
        if self.envelope > 1.0 - 1e-7 {
            self.envelope = 1.0;
            self.busy -= 1;
        }
        let at = self.clock % RAMP;
        self.gains[at] = self.envelope;
        self.gains[at + RAMP] = self.envelope;
        if self.busy == 0 {
            return 1.0;
        }
        let gains = &self.gains[at + 1..=at + RAMP];
        let mut sums = [0.0_f64; SUMS];
        for (gains, weights) in gains.chunks_exact(SUMS).zip(self.ramp.chunks_exact(SUMS)) {
            for ((sum, gain), weight) in sums.iter_mut().zip(gains).zip(weights) {
                *sum += gain * weight;
            }
        }
        sums.iter().sum()
    }

    /// One sample in, the one [`LATENCY`] frames before it out, and the gain
    /// it was given.
    #[inline]
    pub(super) fn tick(&mut self, sample: f64, release_coeff: f64) -> (f64, f64) {
        // A broken sample would stay in the curve: it plays as silence.
        let sample = if sample.is_finite() { sample } else { 0.0 };
        let at = self.clock % TAPS;
        self.heard[at] = sample as f32;
        self.heard[at + TAPS] = sample as f32;
        self.loud = if (sample as f32).abs() > self.harmless {
            TAPS
        } else {
            self.loud.saturating_sub(1)
        };
        let wanted = if self.loud == 0 {
            1.0
        } else {
            (self.ceiling / self.peak()).min(1.0)
        };
        let gain = self.gain(wanted, release_coeff);
        let delayed = std::mem::replace(&mut self.delay[self.clock % LATENCY], sample);
        self.clock = self.clock.wrapping_add(1);
        (delayed * gain, gain)
    }
}

/// Reads the highest point a converter draws, for a meter and off the audio
/// thread: the stage's own curve, without its delay and its gain.
pub struct Meter {
    curve: [[f32; TAPS]; POINTS],
}

impl Default for Meter {
    fn default() -> Self {
        Self {
            curve: std::array::from_fn(|n| point(n as f64 / POINTS as f64).map(|tap| tap as f32)),
        }
    }
}

impl Meter {
    /// The highest point in and between `samples`, as a factor. The first
    /// and the last [`TAPS`]` / 2` are read as samples only: they are in the
    /// middle of an earlier or a later look.
    #[must_use]
    pub fn read(&self, samples: &[f32]) -> f32 {
        let mut peak = samples.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
        if !peak.is_finite() {
            return peak;
        }
        for around in samples.windows(TAPS) {
            // The curve stands hardly ever twice as high as the samples it
            // passes: only near loud ones is it worth reading.
            let near = around[HALF - 4..HALF + 4].iter().fold(0.0_f32, |near, s| near.max(s.abs()));
            if near * 2.0 <= peak {
                continue;
            }
            for taps in &self.curve[1..] {
                let at: f32 = taps.iter().zip(around).map(|(tap, s)| tap * s).sum();
                peak = peak.max(at.abs());
            }
        }
        peak
    }
}
