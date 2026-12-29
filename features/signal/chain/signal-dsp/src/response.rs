//! What a block that is one fixed filter (a cabinet) does to every
//! frequency, for its panel: worked out from its impulse response once, when
//! somebody first looks.

use alloc::sync::Arc;
use alloc::vec::Vec;
use std::sync::OnceLock;

/// The points of a drawn response, from 20 Hz to 20 kHz even in octaves.
pub const POINTS: usize = 128;
/// How many frequencies a point is the mean of.
const WITHIN: usize = 4;
const LOW: f64 = 20.0;
const HIGH: f64 = 20_000.0;
/// What a frequency that doesn't get through reads, dB.
const NOTHING_DB: f64 = -120.0;

/// An impulse response, and what it does to every frequency.
#[derive(Clone)]
pub struct Response(Arc<Kept>);

struct Kept {
    impulse: Vec<f32>,
    rate: f64,
    levels: OnceLock<Vec<f64>>,
}

impl Response {
    #[must_use]
    pub fn new(impulse: Vec<f32>, rate: f64) -> Self {
        Self(Arc::new(Kept {
            impulse,
            rate,
            levels: OnceLock::new(),
        }))
    }

    /// How loud each of [`POINTS`] frequencies comes out, dB under the
    /// loudest. The first call takes a few milliseconds: never call it from
    /// the audio thread.
    #[must_use]
    pub fn levels(&self) -> &[f64] {
        self.0.levels.get_or_init(|| self.0.measured())
    }
}

impl Kept {
    fn measured(&self) -> Vec<f64> {
        let steps = (POINTS * WITHIN) as f64;
        // A band's worth of frequencies, their middle on the point.
        let hz = |step: usize| LOW * (HIGH / LOW).powf((step as f64 + 0.5) / steps);
        let powers: Vec<f64> = (0..POINTS)
            .map(|point| {
                let within = (0..WITHIN).map(|i| self.power(hz(point * WITHIN + i)));
                within.sum::<f64>() / WITHIN as f64
            })
            .collect();
        let loudest = powers.iter().copied().fold(f64::MIN_POSITIVE, f64::max);
        powers
            .iter()
            .map(|power| (10.0 * (power / loudest).log10()).max(NOTHING_DB))
            .collect()
    }

    /// The power of `hz` in the response.
    fn power(&self, hz: f64) -> f64 {
        // Nothing is played above half the rate.
        if hz * 2.0 >= self.rate {
            return 0.0;
        }
        let (sin, cos) = (core::f64::consts::TAU * hz / self.rate).sin_cos();
        let (mut re, mut im, mut c, mut s) = (0.0, 0.0, 1.0, 0.0);
        for tap in &self.impulse {
            let tap = f64::from(*tap);
            re += tap * c;
            im += tap * s;
            (c, s) = (c * cos - s * sin, s * cos + c * sin);
        }
        re * re + im * im
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn point(hz: f64) -> usize {
        ((hz / LOW).ln() / (HIGH / LOW).ln() * POINTS as f64) as usize
    }

    #[test]
    fn a_single_tap_lets_everything_through_alike() {
        let flat = Response::new(vec![0.25], 48_000.0);
        assert_eq!(flat.levels().len(), POINTS);
        assert!(flat.levels().iter().all(|db| db.abs() < 1e-9));
    }

    #[test]
    fn a_response_that_dies_away_takes_the_highs_off_six_db_an_octave() {
        // A first-order low-pass at 500 Hz.
        for rate in [48_000.0, 96_000.0] {
            let fall = -core::f64::consts::TAU * 500.0 / rate;
            let impulse = (0..4096).map(|n| (fall * f64::from(n)).exp() as f32).collect();
            let response = Response::new(impulse, rate);
            let at = |hz: f64| response.levels()[point(hz)];
            assert!(at(40.0) > -0.2, "{}", at(40.0));
            assert!((at(500.0) + 3.0).abs() < 0.4, "{}", at(500.0));
            assert!((at(2000.0) - at(4000.0) - 6.0).abs() < 0.5, "{} {}", at(2000.0), at(4000.0));
        }
    }

    #[test]
    fn silence_and_what_lies_above_half_the_rate_read_as_nothing() {
        assert!(Response::new(vec![0.0; 300], 48_000.0).levels().iter().all(|db| *db == NOTHING_DB));
        assert_eq!(Response::new(vec![1.0], 16_000.0).levels()[POINTS - 1], NOTHING_DB);
    }
}
