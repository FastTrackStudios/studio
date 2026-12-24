//! `macro-modulation`'s parameter values as `parameters`' — the one
//! parameter model — at the old-data edge: what a saved macro bank or rig
//! preset holds ([`ParameterRange`], [`Taper`], [`Unit`],
//! [`ParameterValue`], [`BlockParameter`]) is read as it was and turned
//! into a [`parameters::Parameter`] and a [`Normalized`] here; new code
//! takes `parameters`' types.
//!
//! What doesn't carry over one to one:
//! - `Unit::None` is a bare number (two decimals).
//! - `Unit::Percent` over 0–1 is `parameters`' percent (a plain value from
//!   0 to 1, shown as 0–100 %); over any other range it is that range's
//!   number, written with a `%` ([`parameters::Unit::Other`]).
//! - `Taper::Stepped { steps }` is a linear range in `steps` positions;
//!   fewer than two steps is one position, the minimum (as
//!   `ParameterRange::denormalize` has it): a range from the minimum to
//!   itself.
//! - An old parameter has no default of its own: its value is taken as one.

use parameters::{Normalized, Parameter, ParameterId, Steps};

use crate::parameter::{BlockParameter, ParameterValue};
use crate::range::{ParameterRange, Taper, Unit};

impl Unit {
    /// This unit as `parameters` names it, for a range from `min` to `max`.
    #[must_use]
    pub fn to_parameters(self, min: f32, max: f32) -> parameters::Unit {
        match self {
            Self::None => parameters::Unit::Number { decimals: 2 },
            Self::Hz => parameters::Unit::Hertz,
            Self::Decibels => parameters::Unit::Decibels,
            Self::Seconds => parameters::Unit::Seconds,
            Self::Milliseconds => parameters::Unit::Milliseconds,
            Self::Percent if min >= 0.0 && max <= 1.0 => parameters::Unit::Percent,
            Self::Percent => parameters::Unit::Other("%".into()),
            Self::Ratio => parameters::Unit::Ratio,
            Self::Semitones => parameters::Unit::Semitones,
            Self::Degrees => parameters::Unit::Degrees,
            Self::Beats => parameters::Unit::Beats,
        }
    }
}

impl Taper {
    /// This taper as `parameters`' taper and steps.
    #[must_use]
    pub const fn to_parameters(self) -> (parameters::Taper, Steps) {
        match self {
            Self::Linear => (parameters::Taper::Linear, Steps::Continuous),
            Self::Logarithmic => (parameters::Taper::Logarithmic, Steps::Continuous),
            Self::Stepped { steps } if steps >= 2 => (parameters::Taper::Linear, Steps::Count(steps)),
            Self::Stepped { .. } => (parameters::Taper::Linear, Steps::Continuous),
        }
    }
}

impl ParameterRange {
    /// A parameter over this range, starting at `default` (plain).
    #[must_use]
    pub fn to_parameter(&self, id: impl Into<ParameterId>, name: impl Into<String>, default: f32) -> Parameter {
        let (taper, steps) = self.taper.to_parameters();
        let max = match self.taper {
            Taper::Stepped { steps } if steps < 2 => self.min,
            Taper::Linear | Taper::Logarithmic | Taper::Stepped { .. } => self.max,
        };
        let parameter = Parameter::new(
            id,
            name,
            self.unit.to_parameters(self.min, self.max),
            f64::from(self.min),
            f64::from(max),
            f64::from(default.clamp(self.min.min(max), self.min.max(max))),
        )
        .with_taper(taper);
        Parameter { steps, ..parameter }
    }
}

impl ParameterValue {
    /// The position, as `parameters` holds one.
    #[must_use]
    pub fn to_normalized(self) -> Normalized {
        Normalized::new(f64::from(self.get()))
    }
}

impl BlockParameter {
    /// This parameter, described as `parameters` describes one: its id,
    /// name and range, its current value as the default.
    #[must_use]
    pub fn to_parameter(&self) -> Parameter {
        self.range().to_parameter(ParameterId::name(self.id()), self.name(), self.real())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_logarithmic_hertz_range_is_the_same_curve_in_parameters() {
        let old = ParameterRange::logarithmic(20.0, 20_000.0, Unit::Hz);
        let new = old.to_parameter("freq", "Frequency", 1000.0);
        assert_eq!(new.check(), Ok(()));
        assert_eq!(
            (new.unit.clone(), new.taper, new.steps),
            (parameters::Unit::Hertz, parameters::Taper::Logarithmic, Steps::Continuous)
        );
        for n in [0.0_f32, 0.25, 0.5, 0.9, 1.0] {
            let (a, b) = (f64::from(old.denormalize(n)), new.plain(Normalized::new(f64::from(n))));
            assert!((a - b).abs() / b < 1e-4, "{n}: {a} vs {b}");
        }
    }

    #[test]
    fn a_stepped_range_keeps_its_positions() {
        let old = ParameterRange::stepped(0.0, 3.0, 4, Unit::None);
        let new = old.to_parameter("mode", "Mode", 1.0);
        assert_eq!(new.step_count(), Some(4));
        for n in [0.0_f32, 0.3, 0.5, 0.8, 1.0] {
            assert_eq!(f64::from(old.denormalize(n)), new.plain(Normalized::new(f64::from(n))), "{n}");
        }
        assert_eq!(
            ParameterRange::stepped(2.0, 9.0, 1, Unit::None).to_parameter("x", "X", 5.0).max,
            2.0
        );
    }

    #[test]
    fn percent_is_parameters_percent_only_over_zero_to_one() {
        assert_eq!(Unit::Percent.to_parameters(0.0, 1.0), parameters::Unit::Percent);
        assert_eq!(Unit::Percent.to_parameters(0.0, 100.0), parameters::Unit::Other("%".into()));
    }

    #[test]
    fn a_block_parameter_describes_itself_and_its_value_is_a_position() {
        let p = BlockParameter::ranged("gain", "Gain", -6.0, ParameterRange::linear(-24.0, 24.0, Unit::Decibels));
        let described = p.to_parameter();
        assert_eq!((described.id.clone(), described.default), (ParameterId::name("gain"), -6.0));
        assert!((p.value().to_normalized().get() - 0.375).abs() < 1e-6);
    }
}
