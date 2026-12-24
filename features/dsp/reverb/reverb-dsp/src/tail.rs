//! How long the reverb rings at each frequency, and altogether: what a
//! panel draws the tail's spectrum falling from.
//!
//! A recirculating algorithm's answer is worked out from the coefficients
//! its loop runs on ([`crate::ReverbAlgorithm::tail_t60`]), so it takes
//! microseconds and follows every setting: the space, its size, the decay
//! in any mode, the damping, the bass, the decay bands. `tests/tail.rs`
//! holds it against the decay measured in each band of the algorithm's own
//! impulse response. An algorithm with no loop (a convolution,
//! reflections) has its impulse response rendered and measured instead.
//!
//! For the control side: a chain that plays isn't asked, a second one with
//! the same settings is (`reverb-engine`'s controller keeps it).

use dsp_core::audio::biquad::{Biquad, FilterType};
use dsp_core::num;

use crate::primitives::loop_eq::parallel_t60;
use crate::spectra::{BINS, bin_hz};

/// The tail of one setting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tail {
    /// The decay time (RT60) at each of [`crate::spectra::bin_hz`]'s
    /// frequencies, s. Infinite where the tail holds.
    pub seconds: [f32; BINS],
    /// The decay time of the whole, s: what an RT60 measured on the full
    /// band reads. Infinite when it holds.
    pub overall: f32,
}

impl Tail {
    /// A tail that rings the same at every frequency.
    #[must_use]
    pub fn even(seconds: f64) -> Self {
        let seconds = num::f64_to_f32(seconds);
        Self {
            seconds: [seconds; BINS],
            overall: seconds,
        }
    }

    /// The tail that rings `at(hz)` seconds at each frequency.
    #[must_use]
    pub fn from_curve(at: impl Fn(f64) -> f64) -> Self {
        Self::from_bins(&core::array::from_fn(|k| at(bin_hz(k))))
    }

    /// The tail with each bin's time given, s.
    #[must_use]
    pub fn from_bins(bins: &[f64; BINS]) -> Self {
        let seconds = bins.map(num::f64_to_f32);
        Self {
            overall: num::f64_to_f32(overall(&seconds)),
            seconds,
        }
    }

    /// The decay time at `hz`, between the bins either side of it, s.
    #[must_use]
    pub fn at(&self, hz: f64) -> f64 {
        let (lo, hi) = crate::spectra::RANGE_HZ;
        let at = (hz / lo).max(1e-9).ln() / (hi / lo).ln() * num::count_to_f64(BINS - 1);
        let below = num::f64_to_index(at.max(0.0)).min(BINS - 1);
        let value = |k: usize| self.seconds.get(k.min(BINS - 1)).copied().map_or(0.0, f64::from);
        let (a, b) = (value(below), value(below.saturating_add(1)));
        if a.is_finite() && b.is_finite() {
            (b - a).mul_add((at - num::count_to_f64(below)).clamp(0.0, 1.0), a)
        } else {
            a
        }
    }
}

/// The whole tail's time from its bands': an impulse puts the same energy
/// in every Hz, so each log-spaced bin starts with energy in proportion to
/// its frequency, up to where every engine's own top end rolls off, and
/// the sum is timed as a full-band RT60 is.
fn overall(seconds: &[f32; BINS]) -> f64 {
    const TOP_HZ: f64 = 8_000.0;
    let holds = seconds.iter().filter(|s| !s.is_finite()).count();
    if holds > BINS / 4 {
        return f64::INFINITY;
    }
    parallel_t60(
        seconds
            .iter()
            .enumerate()
            .filter(|(_, s)| s.is_finite())
            .map(|(k, s)| (f64::from(*s), bin_hz(k) / (bin_hz(k) / TOP_HZ).powi(4).mul_add(1.0, 1.0))),
    )
}

/// The decay time of an impulse response around `hz`, s: a two-pass
/// band-pass (Q 1.4), its energy summed backwards, −5 to −35 dB. `None`
/// where it doesn't fall that far.
#[must_use]
pub fn measured_t60(left: &[f64], right: &[f64], sample_rate: f64, hz: f64) -> Option<f64> {
    let mut energy = vec![0.0_f64; left.len().min(right.len())];
    for channel in [left, right] {
        let mut bands = [Biquad::new(), Biquad::new()];
        for band in &mut bands {
            band.set(FilterType::Bandpass, hz, 1.4, sample_rate);
        }
        for (e, x) in energy.iter_mut().zip(channel) {
            let y = bands.iter_mut().fold(*x, |x, band| band.tick(x, 0));
            *e += y * y;
        }
    }
    fall_time(energy, sample_rate)
}

/// The decay time of a whole impulse response, s, measured alike.
#[must_use]
pub fn measured_overall(left: &[f64], right: &[f64], sample_rate: f64) -> Option<f64> {
    fall_time(left.iter().zip(right).map(|(l, r)| l.mul_add(*l, r * r)).collect(), sample_rate)
}

/// Twice the time the energy still to come takes from −5 to −35 dB.
fn fall_time(mut energy: Vec<f64>, sample_rate: f64) -> Option<f64> {
    let mut total = 0.0;
    for e in energy.iter_mut().rev() {
        total += *e;
        *e = total;
    }
    if total <= 0.0 {
        return None;
    }
    let reaches = |db: f64| energy.iter().position(|e| *e <= total * 10.0_f64.powf(-db / 10.0));
    let (from, to) = (reaches(5.0)?, reaches(35.0)?);
    (to > from).then(|| 2.0 * num::count_to_f64(to.saturating_sub(from)) / sample_rate)
}

/// The tail of an impulse response, measured in third-octave steps. A band
/// that doesn't fall 35 dB before the end takes the whole's time.
#[must_use]
pub fn measured(left: &[f64], right: &[f64], sample_rate: f64) -> Tail {
    const STEPS: usize = 28;
    let overall = measured_overall(left, right, sample_rate).unwrap_or(0.0);
    let mut points = [(0.0_f64, 0.0_f64); STEPS];
    for (k, point) in points.iter_mut().enumerate() {
        let hz = 31.25 * (num::count_to_f64(k) / 3.0).exp2();
        *point = (
            hz,
            measured_t60(left, right, sample_rate, hz.min(sample_rate * 0.42)).unwrap_or(overall),
        );
    }
    let mut tail = Tail::from_curve(|hz| {
        let [first, ..] = points;
        let last = points.last().copied().unwrap_or(first);
        if hz <= first.0 {
            return first.1;
        }
        points
            .windows(2)
            .find(|w| w.get(1).is_some_and(|p| hz <= p.0))
            .map_or(last.1, |w| match w {
                [(f0, t0), (f1, t1)] => (t1 - t0).mul_add((hz / f0).ln() / (f1 / f0).ln(), *t0),
                _ => last.1,
            })
    });
    tail.overall = num::f64_to_f32(overall);
    tail
}
