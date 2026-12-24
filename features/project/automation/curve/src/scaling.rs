//! How a volume envelope's points are joined: in amplitude, or along a
//! fader's travel (REAPER's "fader scaling", a volume envelope's
//! `VOLTYPE 1`, its default). A fader-scaled envelope keeps its points as
//! gains, but a segment between two moves evenly along the fader, so a
//! fade down to −12 dB is at −5.6 dB halfway, not −4.1 dB.
//!
//! REAPER's fader position `x` (0 is silence, 0 dB is 0.716, +12 dB is 1)
//! gives the gain `k · (x³ + x⁶)`, `k` half of +12 dB's gain: read from
//! REAPER 7's `ScaleToEnvelopeMode(1, v)` over −150 to +24 dB (to 4e-9
//! of its value) and from its renders of fader-scaled ramps (to 5e-7 dB).
//! A player keeps a fader-scaled envelope's points in positions
//! ([`Scaling::to_curve`]), joins them as any curve, and turns each value
//! back into a gain ([`Scaling::gain`]): two multiplications a frame.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::maths::powf;

/// How a volume envelope's points are joined.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Scaling {
    /// Straight lines between gains.
    #[default]
    Amplitude,
    /// Straight lines along REAPER's fader.
    Fader,
}

/// Half of +12 dB's gain: the fader's gain at position `x` is `K · (x³ + x⁶)`.
const K: f64 = 1.990_535_852_767_487;

/// The gain at fader position `position` (0 to about 1.33, +24 dB).
pub fn fader_gain(position: f64) -> f64 {
    let position = position.max(0.0);
    let cube = position * position * position;
    K * (cube + cube * cube)
}

/// The fader position that gives `gain`: [`fader_gain`]'s inverse.
pub fn gain_fader(gain: f64) -> f64 {
    if gain.is_nan() || gain <= 0.0 {
        return 0.0;
    }
    // x³ is the positive root of u² + u − gain/K.
    let cube = (powf(1.0 + 4.0 * gain / K, 0.5) - 1.0) / 2.0;
    powf(cube, 1.0 / 3.0)
}

impl Scaling {
    /// A point's value as a curve joins it: its gain, or its fader position.
    pub fn to_curve(self, gain: f64) -> f64 {
        match self {
            Scaling::Amplitude => gain,
            Scaling::Fader => gain_fader(gain),
        }
    }

    /// The gain a value on the joined curve is: [`to_curve`](Self::to_curve)'s inverse.
    pub fn gain(self, value: f64) -> f64 {
        match self {
            Scaling::Amplitude => value,
            Scaling::Fader => fader_gain(value),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REAPER 7's `ScaleToEnvelopeMode(1, v)` (its positions are ours × 1000).
    const REAPER: [(f64, f64); 7] = [
        (-60.0, 79.482_342_854_381_855),
        (-12.0, 483.949_608_950_064_6),
        (-6.0, 592.848_335_994_545_2),
        (0.0, 716.217_850_312_607_5),
        (6.0, 852.286_980_303_257_2),
        (12.0, 1000.0),
        (24.0, 1332.454_014_073_449_6),
    ];

    fn gain_of(db: f64) -> f64 {
        powf(10.0, db / 20.0)
    }

    #[test]
    fn the_fader_is_reapers() {
        for (db, reaper) in REAPER {
            let position = gain_fader(gain_of(db));
            assert!(
                (position * 1000.0 - reaper).abs() < 1e-6,
                "{db} dB: {} against REAPER's {reaper}",
                position * 1000.0
            );
            assert!((fader_gain(reaper / 1000.0) / gain_of(db) - 1.0).abs() < 1e-9, "{db} dB back");
        }
        assert_eq!((gain_fader(0.0), fader_gain(0.0)), (0.0, 0.0));
    }

    /// A REAPER render of a fader-scaled ramp from 0 dB to −12 dB over a
    /// second, on a constant signal: its level at each tenth.
    #[test]
    fn a_ramp_along_the_fader_is_reapers() {
        let reaper = [
            0.882_58, 0.777_13, 0.682_55, 0.597_82, 0.522_02, 0.454_3, 0.393_9, 0.340_13, 0.292_36,
        ];
        let (from, to) = (Scaling::Fader.to_curve(1.0), Scaling::Fader.to_curve(0.25));
        for (n, heard) in reaper.into_iter().enumerate() {
            let x = (n + 1) as f64 / 10.0;
            let gain = Scaling::Fader.gain(from + (to - from) * x);
            assert!((gain - heard).abs() < 1e-4, "at {x}: {gain} against {heard}");
        }
        assert_eq!(Scaling::Amplitude.gain(Scaling::Amplitude.to_curve(0.3)), 0.3);
    }
}
