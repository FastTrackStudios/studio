//! What a flanger's comb, a phaser's notches and a wah's filter do to each
//! frequency, dB.

use std::f64::consts::{PI, TAU};
use std::ops::{Add, Div, Mul};

use modulation::profiles::Circuit;

use super::{Moment, Picture, Side};
use crate::chorus::chain::{engine_makeup, mix_gains};
use crate::chorus::engine::feedback_makeup;
use crate::phaser;
use crate::wah::filter::{WahFilter, mix_weights};

/// The rate the filters are drawn at. Their curves hardly differ at another.
pub(super) const RATE: f64 = 48_000.0;
/// Quieter than this is drawn as this.
const FLOOR_DB: f64 = -90.0;

/// Just enough complex arithmetic for a transfer function.
#[derive(Clone, Copy)]
struct Complex(f64, f64);

impl Complex {
    /// One, turned back by `turns`.
    fn delayed(turns: f64) -> Self {
        let (sin, cos) = (turns * TAU).sin_cos();
        Self(cos, -sin)
    }

    fn db(self) -> f64 {
        (10.0 * self.0.mul_add(self.0, self.1 * self.1).log10()).max(FLOOR_DB)
    }
}

impl From<f64> for Complex {
    fn from(real: f64) -> Self {
        Self(real, 0.0)
    }
}

impl Add for Complex {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self(self.0 + other.0, self.1 + other.1)
    }
}

impl Mul for Complex {
    type Output = Self;
    fn mul(self, other: Self) -> Self {
        Self(
            self.0.mul_add(other.0, -(self.1 * other.1)),
            self.0.mul_add(other.1, self.1 * other.0),
        )
    }
}

impl Div for Complex {
    type Output = Self;
    fn div(self, by: Self) -> Self {
        let size = by.0.mul_add(by.0, by.1 * by.1);
        let turned = self * Self(by.0, -by.1);
        Self(turned.0 / size, turned.1 / size)
    }
}

impl Picture {
    /// What one side of a flanger does at `hz`, dB, its voices standing at
    /// `at`: the dry sound and every voice that side hears, fed back. The
    /// bucket brigade's own filters, which close at the top, aren't in it.
    #[must_use]
    pub fn comb_db(&self, side: Side, hz: f64, at: Moment) -> f64 {
        let s = &self.settings;
        let Circuit::Delay { engine, effect } = s.circuit else {
            return 0.0;
        };
        let (dry, wet) = mix_gains(effect, s.mix);
        let wet = wet * engine_makeup(engine, effect) * feedback_makeup(s.feedback);
        self.voices
            .iter()
            .fold(Complex::from(dry), |sum, voice| {
                let gain = match side {
                    Side::First => voice.left,
                    Side::Second => voice.right,
                };
                let late = Complex::delayed(hz * voice.delay_ms(at) / 1000.0);
                sum + Complex::from(wet * gain) * late / (Complex::from(1.0) + Complex::from(-s.feedback) * late)
            })
            .db()
    }

    /// What one side of a phaser does at `hz`, dB, `cycles` into its sweep:
    /// the sound with what its filters make of it, that fed back.
    #[must_use]
    pub fn phaser_db(&self, side: Side, hz: f64, cycles: f64) -> f64 {
        let s = &self.settings;
        let feedback = s.feedback.clamp(0.0, phaser::MOST_FED_BACK);
        // An allpass turns the phase twice as far as a lowpass there does.
        let turned = (phaser::warped(hz, RATE) / phaser::warped(self.filters_hz(side, cycles), RATE)).atan() / PI;
        let turned = Complex::delayed(turned * (2 * self.notches()) as f64);
        let phased = Complex::from(0.5 * phaser::makeup(feedback)) * (Complex::from(1.0) + turned)
            / (Complex::from(1.0) + Complex::from(-feedback) * turned);
        (Complex::from(1.0 - s.mix) + Complex::from(s.mix) * phased).db()
    }

    /// What the wah does at `hz`, dB, standing at `position` (0 to 1).
    #[must_use]
    pub fn wah_db(&self, hz: f64, position: f64) -> f64 {
        let s = &self.settings;
        let (f, q) = WahFilter::coefficients(WahFilter::frequency(position), s.resonance, RATE);
        let (low, band, high) = mix_weights(s.shape);
        // The state-variable filter's three outputs over one denominator,
        // `z` a sample's delay.
        let z = Complex::delayed(hz / RATE);
        let gone = Complex::from(1.0) + Complex::from(-1.0) * z;
        let under = gone * gone + Complex::from(f * f) * z + Complex::from(f * q) * z * gone;
        let stage = (Complex::from(low * f * f) * z + Complex::from(band * f) * gone + Complex::from(high) * gone * gone) / under;
        let wet = (1..s.stages.clamp(1, 4)).fold(stage, |all, _| all * stage);
        (Complex::from(1.0 - s.mix) + Complex::from(s.mix) * wet).db()
    }
}
