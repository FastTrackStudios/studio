//! The Decay Rate EQ for any recirculating loop, and how long a loop rings
//! at a frequency.
//!
//! A loop that loses `L(f)` dB each time round, `P(f)` seconds apart, rings
//! for `60 · P / L` seconds. To make it ring `r` times as long at `f`, its
//! loss there has to become `L / r`: a filter inside the loop with a gain of
//! `L · (1 − 1/r)` dB, a boost towards (never past) unity for a longer
//! decay and a cut for a shorter one. [`LoopEq`] designs that filter for
//! each decay band from the loop's own loss, which the algorithm gives it
//! as a function of frequency, and holds every combination of bands short
//! of a runaway: what is left of the loss is at least 5 % of it, at every
//! frequency, measured on the filters as designed.
//!
//! With no active band it costs one comparison a sample and changes
//! nothing.
//!
//! The design runs on the audio thread, at every block while a band is
//! automated and at every 32 frames of a decay ramp, so it is made for that:
//! the frequencies the guard looks at are worked out once ([`Designer`]),
//! the loop's loss is read once a design, a pass of the guard takes one
//! logarithm a frequency however many bands there are, and the same bands
//! on the same loss are not designed again.

use dsp_core::num;

use dsp_core::audio::biquad::{Biquad, FilterType};
use realfft::num_complex::Complex64;

use crate::algorithm::{DECAY_BANDS, DECAY_RATE_MAX, DECAY_RATE_MIN, DecayBand};

/// The deepest cut a band makes in one trip, dB: the loop is silent there
/// after a trip or two, and a deeper filter would only be a worse one.
const MAX_CUT_DB: f64 = 60.0;
/// The part of a loop's loss the boosts may take back.
const GUARD: f64 = 0.95;
/// Where the guard looks, log-spaced over the audible band.
const GUARD_POINTS: usize = 64;

/// `z⁻¹` at `hz`.
#[must_use]
pub fn unit_delay(hz: f64, sample_rate: f64) -> Complex64 {
    Complex64::from_polar(1.0, -core::f64::consts::TAU * hz / sample_rate)
}

/// A linear gain's loss in dB (positive for a gain under one).
#[must_use]
pub fn loss_db(gain: f64) -> f64 {
    -20.0 * gain.max(1e-15).log10()
}

/// What a read that wanders between samples loses at `hz` to its linear
/// interpolation, dB: the power response averaged over every fraction.
#[must_use]
pub fn interpolation_loss_db(hz: f64, sample_rate: f64) -> f64 {
    let cos = (core::f64::consts::TAU * hz / sample_rate).cos();
    -10.0 * (1.0 - (1.0 - cos) / 3.0).max(1e-9).log10()
}

/// How long a loop rings at a frequency where it takes `period_s` to go
/// round and loses `loss_db` on the way: infinite where it loses nothing.
#[must_use]
pub fn loop_t60(period_s: f64, loss_db: f64) -> f64 {
    if loss_db <= 1e-9 {
        f64::INFINITY
    } else {
        60.0 * period_s / loss_db
    }
}

/// What to multiply a loop's gain by so its tail holds: the frequency it
/// loses least at comes to next to no loss, and none goes past unity.
/// `loss(hz)` is what it loses now, dB.
#[must_use]
pub fn holding_gain(sample_rate: f64, loss: impl Fn(f64) -> f64) -> f64 {
    /// Left of the loss, dB a trip: a loop of 50 ms falls a dB in 25 s.
    const LEFT_DB: f64 = 0.002;
    let top = (sample_rate * 0.45).min(20_000.0);
    let step = (top / 20.0).powf(1.0 / num::count_to_f64(GUARD_POINTS - 1));
    let mut hz = 20.0;
    let mut least = f64::INFINITY;
    for _ in 0..GUARD_POINTS {
        least = least.min(loss(hz));
        hz *= step;
    }
    10.0_f64.powf((least - LEFT_DB) / 20.0)
}

/// How long the sum of parallel tails rings (`(t60, energy at the start)`
/// each): the time the summed energy takes from −5 to −35 dB of what is
/// left to come, doubled, as an RT60 is measured. Infinite when one of them
/// holds.
#[must_use]
pub fn parallel_t60(tails: impl Iterator<Item = (f64, f64)> + Clone) -> f64 {
    let longest = tails.clone().fold(0.0_f64, |t, (t60, _)| t.max(t60));
    if !longest.is_finite() {
        return f64::INFINITY;
    }
    if longest <= 0.0 {
        return 0.0;
    }
    // What is still to come after `t`: each tail's energy falls 60 dB in
    // its own t60, so its integral from `t` on is that times its t60.
    let left = |t: f64| -> f64 {
        tails
            .clone()
            .filter(|(t60, _)| *t60 > 0.0)
            .map(|(t60, energy)| energy * t60 * (-13.815_510_557_964_274 * t / t60).exp())
            .sum()
    };
    let total = left(0.0);
    if total <= 0.0 {
        return 0.0;
    }
    let reaches = |db: f64| -> f64 {
        let goal = total * 10.0_f64.powf(-db / 10.0);
        let (mut lo, mut hi) = (0.0, longest);
        for _ in 0..40 {
            let mid = 0.5 * (lo + hi);
            if left(mid) > goal { lo = mid } else { hi = mid }
        }
        0.5 * (lo + hi)
    };
    2.0 * (reaches(35.0) - reaches(5.0))
}

/// A biquad's response at `z⁻¹` = `z`.
#[must_use]
pub fn biquad_response(filter: &Biquad, z: Complex64) -> Complex64 {
    let z2 = z * z;
    (z * filter.b1 + z2 * filter.b2 + filter.b0) / (z * filter.a1 + z2 * filter.a2 + 1.0)
}

/// A guard frequency, and `z⁻¹` and `z⁻²` there.
#[derive(Clone, Copy, Default)]
struct Point {
    hz: f64,
    cos: f64,
    sin: f64,
    cos2: f64,
    sin2: f64,
}

/// What a loop's design keeps from one to the next: where the guard looks,
/// and what the last one was made from. No allocation.
pub struct Designer {
    sample_rate: f64,
    points: [Point; GUARD_POINTS],
    /// The last design's bands and loss: the same again is already made.
    made: bool,
    bands: [DecayBand; DECAY_BANDS],
    loss: [f64; GUARD_POINTS],
}

impl Default for Designer {
    fn default() -> Self {
        Self::new()
    }
}

/// What a design did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Designed {
    /// No band is active.
    Flat,
    /// The filters are new.
    New,
    /// The filters are the last design's, which these settings give again.
    Same,
}

impl Designer {
    #[must_use]
    pub fn new() -> Self {
        Self {
            sample_rate: 0.0,
            points: [Point::default(); GUARD_POINTS],
            made: false,
            bands: [DecayBand::default(); DECAY_BANDS],
            loss: [0.0; GUARD_POINTS],
        }
    }

    fn look_at(&mut self, sample_rate: f64) {
        if self.sample_rate == sample_rate {
            return;
        }
        self.sample_rate = sample_rate;
        self.made = false;
        let top = (sample_rate * 0.45).min(20_000.0);
        let step = (top / 20.0).powf(1.0 / num::count_to_f64(GUARD_POINTS - 1));
        let mut hz = 20.0;
        for point in &mut self.points {
            let z = unit_delay(hz, sample_rate);
            let z2 = z * z;
            *point = Point {
                hz,
                cos: z.re,
                sin: z.im,
                cos2: z2.re,
                sin2: z2.im,
            };
            hz *= step;
        }
    }

    /// Design the bands' filters for a loop that loses `loss(hz)` dB a trip.
    /// `filters` and `on` are what the last design left there.
    pub fn design(
        &mut self,
        bands: &[DecayBand; DECAY_BANDS],
        sample_rate: f64,
        loss: impl Fn(f64) -> f64,
        filters: &mut [Biquad; DECAY_BANDS],
        on: &mut [bool; DECAY_BANDS],
    ) -> Designed {
        if !bands.iter().any(DecayBand::is_active) {
            *on = [false; DECAY_BANDS];
            self.made = false;
            return Designed::Flat;
        }
        self.look_at(sample_rate);
        let mut same = self.made && self.bands == *bands;
        for (held, point) in self.loss.iter_mut().zip(&self.points) {
            let now = loss(point.hz);
            same &= *held == now;
            *held = now;
        }
        if same {
            return Designed::Same;
        }
        self.bands = *bands;
        self.made = true;
        design(self, loss, filters, on);
        Designed::New
    }

    /// The filters' largest total boost, as a multiple of what the guard
    /// lets them have where it is.
    fn worst_excess(&self, filters: &[Biquad; DECAY_BANDS], on: &[bool; DECAY_BANDS]) -> f64 {
        // Each filter's power at every point, multiplied up: one logarithm a
        // point then gives the sum of their dB.
        let mut power = [1.0_f64; GUARD_POINTS];
        for (f, _) in filters.iter().zip(on).filter(|(_, on)| **on) {
            for (power, p) in power.iter_mut().zip(&self.points) {
                let zeros = (f.b0 + f.b1 * p.cos + f.b2 * p.cos2, f.b1 * p.sin + f.b2 * p.sin2);
                let poles = (1.0 + f.a1 * p.cos + f.a2 * p.cos2, f.a1 * p.sin + f.a2 * p.sin2);
                *power *= (zeros.0 * zeros.0 + zeros.1 * zeros.1) / (poles.0 * poles.0 + poles.1 * poles.1);
            }
        }
        let mut worst = 0.0_f64;
        for (power, loss) in power.iter().zip(&self.loss) {
            if *power <= 1.0 {
                continue;
            }
            let boost = 10.0 * power.log10();
            // A tenth of a dB at an edge is the filters' own, not a band's.
            if boost > 1e-3 {
                worst = worst.max(boost / (GUARD * loss).max(1e-3));
            }
        }
        worst
    }
}

/// [`Designer::design`], for bands of which one at least is active.
fn design(designer: &Designer, loss: impl Fn(f64) -> f64, filters: &mut [Biquad; DECAY_BANDS], on: &mut [bool; DECAY_BANDS]) {
    let (bands, sample_rate) = (&designer.bands, designer.sample_rate);
    let mut gains = [0.0_f64; DECAY_BANDS];
    let mut boosts = false;
    for ((band, gain), (filter, on)) in bands.iter().zip(&mut gains).zip(filters.iter_mut().zip(on.iter_mut())) {
        if !band.is_active() {
            *on = false;
            continue;
        }
        if !*on {
            // What it held when it last ran is long out of date.
            filter.reset();
        }
        *on = true;
        // A shelf is designed for the loss an octave into its plateau; a
        // bell for the loss at its centre.
        let at = match band.shape {
            1 => band.freq_hz * 0.5,
            2 => band.freq_hz * 2.0,
            _ => band.freq_hz,
        }
        .clamp(20.0, sample_rate * 0.45);
        let rate = band.rate.clamp(DECAY_RATE_MIN, DECAY_RATE_MAX);
        *gain = (loss(at).max(0.0) * (1.0 - 1.0 / rate)).max(-MAX_CUT_DB);
        boosts |= *gain > 0.0;
    }
    set_filters(bands, &gains, 1.0, sample_rate, filters);
    if !boosts {
        return;
    }
    // The runaway guard, on the filters as they came out. A boost's share of
    // the total isn't linear in its gain, so scale and look again.
    let mut scale = 1.0;
    for _ in 0..4 {
        let excess = designer.worst_excess(filters, on);
        if excess <= 1.0 {
            return;
        }
        scale *= 0.98 / excess;
        set_filters(bands, &gains, scale, sample_rate, filters);
    }
    if designer.worst_excess(filters, on) > 1.0 {
        set_filters(bands, &gains, 0.0, sample_rate, filters);
    }
}

fn set_filters(
    bands: &[DecayBand; DECAY_BANDS],
    gains: &[f64; DECAY_BANDS],
    boosts: f64,
    sample_rate: f64,
    filters: &mut [Biquad; DECAY_BANDS],
) {
    for ((band, gain), filter) in bands.iter().zip(gains).zip(filters.iter_mut()) {
        if !band.is_active() {
            continue;
        }
        let gain_db = if *gain > 0.0 { gain * boosts } else { *gain };
        let shape = match band.shape {
            1 => FilterType::LowShelf { gain_db },
            2 => FilterType::HighShelf { gain_db },
            _ => FilterType::Peak { gain_db },
        };
        filter.set(
            shape,
            band.freq_hz.clamp(20.0, sample_rate * 0.45),
            band.q.clamp(0.1, 18.0),
            sample_rate,
        );
    }
}

/// The filters' gain at `hz`, dB.
#[must_use]
pub fn total_db(filters: &[Biquad; DECAY_BANDS], on: &[bool; DECAY_BANDS], hz: f64, sample_rate: f64) -> f64 {
    let z = unit_delay(hz, sample_rate);
    let power: f64 = filters
        .iter()
        .zip(on)
        .filter(|(_, on)| **on)
        .map(|(filter, _)| biquad_response(filter, z).norm_sqr())
        .product();
    10.0 * power.max(1e-300).log10()
}

/// Copy `from`'s coefficients into `into`, whose sound stays its own.
pub fn copy_coefficients(from: &[Biquad; DECAY_BANDS], into: &mut [Biquad; DECAY_BANDS]) {
    for (from, into) in from.iter().zip(into) {
        (into.b0, into.b1, into.b2, into.a1, into.a2) = (from.b0, from.b1, from.b2, from.a1, from.a2);
    }
}

/// The decay bands in one loop, or in a left and right pair that lose the
/// same (channels 0 and 1).
pub struct LoopEq {
    filters: [Biquad; DECAY_BANDS],
    on: [bool; DECAY_BANDS],
    any: bool,
    designer: Designer,
}

impl Default for LoopEq {
    fn default() -> Self {
        Self::new()
    }
}

impl LoopEq {
    #[must_use]
    pub fn new() -> Self {
        Self {
            filters: core::array::from_fn(|_| Biquad::new()),
            on: [false; DECAY_BANDS],
            any: false,
            designer: Designer::new(),
        }
    }

    /// The bands, for a loop that loses `loss(hz)` dB between one pass
    /// through this filter and the next.
    pub fn set(&mut self, bands: &[DecayBand; DECAY_BANDS], sample_rate: f64, loss: impl Fn(f64) -> f64) {
        self.any = self.designer.design(bands, sample_rate, loss, &mut self.filters, &mut self.on) != Designed::Flat;
    }

    /// Take another loop's design: a loop that loses the same.
    pub fn follow(&mut self, other: &Self) {
        if other.any {
            for ((filter, was), is) in self.filters.iter_mut().zip(&self.on).zip(&other.on) {
                if *is && !*was {
                    filter.reset();
                }
            }
            copy_coefficients(&other.filters, &mut self.filters);
        }
        self.on = other.on;
        self.any = other.any;
    }

    /// Whether any band is active.
    #[must_use]
    pub const fn is_on(&self) -> bool {
        self.any
    }

    /// Its gain at `hz`, dB.
    #[must_use]
    pub fn db_at(&self, hz: f64, sample_rate: f64) -> f64 {
        if self.any {
            total_db(&self.filters, &self.on, hz, sample_rate)
        } else {
            0.0
        }
    }

    /// One sample of loop `channel` (0 or 1).
    #[inline]
    pub fn tick(&mut self, x: f64, channel: usize) -> f64 {
        if self.any { self.filter(x, channel) } else { x }
    }

    fn filter(&mut self, x: f64, channel: usize) -> f64 {
        self.filters
            .iter_mut()
            .zip(&self.on)
            .filter(|(_, on)| **on)
            .fold(x, |x, (filter, _)| filter.tick(x, channel))
    }

    pub fn reset(&mut self) {
        for filter in &mut self.filters {
            filter.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;

    fn bands(set: &[(u32, f64, f64, f64)]) -> [DecayBand; DECAY_BANDS] {
        let mut bands = [DecayBand::default(); DECAY_BANDS];
        for (band, &(shape, freq_hz, rate, q)) in bands.iter_mut().zip(set) {
            *band = DecayBand { shape, freq_hz, rate, q };
        }
        bands
    }

    #[test]
    fn a_bell_gives_its_centre_the_loss_that_decay_needs() {
        for rate in [0.1, 0.25, 0.5, 2.0, 4.0] {
            let mut eq = LoopEq::new();
            eq.set(&bands(&[(0, 1000.0, rate, 1.0)]), RATE, |_| 3.0);
            let left = 3.0 - eq.db_at(1000.0, RATE);
            assert!((3.0 / left / rate - 1.0).abs() < 0.01, "rate {rate}: {left} dB left of 3");
            let share = eq.db_at(60.0, RATE) / eq.db_at(1000.0, RATE);
            assert!(share.abs() < 0.05, "far from the band next to nothing moves: {share} of its gain");
        }
    }

    #[test]
    fn no_combination_of_bands_makes_the_loop_run_away() {
        let everything = bands(&[
            (1, 200.0, 4.0, 0.7),
            (0, 150.0, 4.0, 0.3),
            (0, 400.0, 4.0, 0.3),
            (0, 800.0, 4.0, 2.0),
            (0, 900.0, 4.0, 2.0),
            (0, 3000.0, 4.0, 0.2),
            (2, 2000.0, 4.0, 0.7),
            (2, 1000.0, 4.0, 1.5),
        ]);
        for loss in [0.01, 0.5, 6.0, 20.0] {
            let curve = move |hz: f64| loss * (1.0 + hz / 4000.0);
            let mut eq = LoopEq::new();
            eq.set(&everything, RATE, curve);
            let mut hz = 20.0;
            while hz < 20_000.0 {
                let left = curve(hz) - eq.db_at(hz, RATE);
                assert!(left > 0.02 * curve(hz), "{loss} dB a trip: {left} left at {hz} Hz");
                hz *= 1.01;
            }
        }
    }

    #[test]
    fn a_loop_that_holds_stays_held() {
        let mut eq = LoopEq::new();
        eq.set(&bands(&[(0, 1000.0, 0.25, 1.0), (1, 100.0, 4.0, 0.7)]), RATE, |_| 0.0);
        assert!(eq.db_at(1000.0, RATE).abs() < 1e-6 && eq.db_at(50.0, RATE).abs() < 1e-6);
    }

    #[test]
    fn the_same_bands_on_the_same_loss_are_designed_once() {
        let (mut designer, mut filters, mut on) = (Designer::new(), core::array::from_fn(|_| Biquad::new()), [false; DECAY_BANDS]);
        let set = bands(&[(0, 1000.0, 2.0, 1.0)]);
        let mut made =
            |bands: &[DecayBand; DECAY_BANDS], rate: f64, loss: f64| designer.design(bands, rate, |_| loss, &mut filters, &mut on);
        assert_eq!(made(&set, RATE, 3.0), Designed::New);
        assert_eq!(made(&set, RATE, 3.0), Designed::Same);
        assert_eq!(made(&set, RATE, 2.0), Designed::New, "the loop loses less");
        assert_eq!(made(&set, 96_000.0, 2.0), Designed::New, "another sample rate");
        assert_eq!(made(&bands(&[]), 96_000.0, 2.0), Designed::Flat);
        assert_eq!(made(&set, 96_000.0, 2.0), Designed::New, "its filters start again");
    }

    #[test]
    fn flat_bands_change_no_sample() {
        let mut eq = LoopEq::new();
        eq.set(&[DecayBand::default(); DECAY_BANDS], RATE, |_| 3.0);
        assert!(!eq.is_on() && eq.tick(0.3, 0).to_bits() == 0.3_f64.to_bits());
    }

    #[test]
    fn parallel_tails_ring_like_one_when_they_are_alike_and_like_the_longest_late() {
        let same = parallel_t60([(2.0, 1.0), (2.0, 0.3)].into_iter());
        assert!((same - 2.0).abs() < 1e-3, "{same}");
        let mixed = parallel_t60([(1.0, 1.0), (3.0, 1.0)].into_iter());
        assert!(mixed > 2.0 && mixed < 3.0, "{mixed}");
        assert!(parallel_t60([(1.0, 1.0), (f64::INFINITY, 1.0)].into_iter()).is_infinite());
    }
}
