//! The drum trigger's parameters, as `parameters` describes any
//! processor's, and what it picks between: the onset detection algorithms
//! ([`DetectAlgorithm`]) and the velocity curves ([`VelocityCurve`]), moved
//! here from `drum-trigger-dsp` so that a face needs no DSP.
//!
//! The ids, names, ranges, tapers and defaults are the plug-in's (FTS
//! Trigger's tree, `drum-trigger-view`'s `ui/params.rs`, moved from old
//! Studio's `plugin-ui` at `6985ad98f`; `drum-trigger-view`'s
//! `tests/parameters.rs` holds the two equal). The choices' names are the
//! plug-in's too (its `value_to_string`s).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;

use alloc::vec::Vec;

use parameters::{Parameter, Taper, Unit};

/// Detection algorithm selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectAlgorithm {
    /// Time-domain envelope following (lowest latency, suitable for live).
    PeakEnvelope,
    /// Spectral flux onset detection (FFT-based).
    SpectralFlux,
    /// `SuperFlux` with vibrato suppression (FFT-based, highest accuracy).
    SuperFlux,
    /// High frequency content — best for percussive onsets.
    Hfc,
    /// Complex domain — catches soft/tonal onsets.
    ComplexDomain,
    /// Rectified complex domain — best single classical ODF.
    RectifiedComplexDomain,
    /// Modified KL divergence — sensitive to quiet onsets.
    ModifiedKl,
}

impl DetectAlgorithm {
    /// Every one, in the order of the plug-in's choice.
    pub const ALL: [DetectAlgorithm; 7] = [
        DetectAlgorithm::PeakEnvelope,
        DetectAlgorithm::SpectralFlux,
        DetectAlgorithm::SuperFlux,
        DetectAlgorithm::Hfc,
        DetectAlgorithm::ComplexDomain,
        DetectAlgorithm::RectifiedComplexDomain,
        DetectAlgorithm::ModifiedKl,
    ];

    /// The algorithm at a choice's index (anything else is the peak
    /// envelope, as the plug-in reads it).
    #[must_use]
    pub fn from_index(index: usize) -> DetectAlgorithm {
        DetectAlgorithm::ALL.get(index).copied().unwrap_or(DetectAlgorithm::PeakEnvelope)
    }

    /// Its name on the choice.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            DetectAlgorithm::PeakEnvelope => "Peak Env",
            DetectAlgorithm::SpectralFlux => "Spectral Flux",
            DetectAlgorithm::SuperFlux => "SuperFlux",
            DetectAlgorithm::Hfc => "HFC",
            DetectAlgorithm::ComplexDomain => "Complex",
            DetectAlgorithm::RectifiedComplexDomain => "Rect Complex",
            DetectAlgorithm::ModifiedKl => "Mod KL",
        }
    }
}

/// Velocity curve shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VelocityCurve {
    /// Linear mapping.
    Linear,
    /// Logarithmic (more sensitive to soft hits).
    Logarithmic,
    /// Exponential (more sensitive to hard hits).
    Exponential,
    /// Fixed velocity (ignores input level).
    Fixed,
}

impl VelocityCurve {
    /// Every one, in the order of the plug-in's choice.
    pub const ALL: [VelocityCurve; 4] = [
        VelocityCurve::Linear,
        VelocityCurve::Logarithmic,
        VelocityCurve::Exponential,
        VelocityCurve::Fixed,
    ];

    /// The curve at a choice's index (anything else is linear).
    #[must_use]
    pub fn from_index(index: usize) -> VelocityCurve {
        VelocityCurve::ALL.get(index).copied().unwrap_or(VelocityCurve::Linear)
    }

    /// Its name on the choice.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            VelocityCurve::Linear => "Linear",
            VelocityCurve::Logarithmic => "Log",
            VelocityCurve::Exponential => "Exp",
            VelocityCurve::Fixed => "Fixed",
        }
    }
}

/// The parameters' ids, as the plug-in has them (persisted: never change).
pub mod id {
    pub const THRESHOLD: &str = "threshold";
    pub const SENSITIVITY: &str = "sensitivity";
    pub const RETRIGGER: &str = "retrigger";
    pub const NOTE: &str = "note";
    pub const VELOCITY_MIN: &str = "vel_min";
    pub const VELOCITY_MAX: &str = "vel_max";
    pub const LISTEN: &str = "listen";
    pub const SIDECHAIN_HIGH_PASS: &str = "sc_hpf";
    pub const SIDECHAIN_LOW_PASS: &str = "sc_lpf";
    pub const ALGORITHM: &str = "algorithm";
    pub const VELOCITY_CURVE: &str = "vel_curve";
    pub const DYNAMICS: &str = "dynamics";
}

/// The note a new trigger plays: 36, C1, a kick.
pub const DEFAULT_NOTE: u8 = 36;

/// How many parameters there are ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = 12;

/// Where parameter `id` is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == parameters::ParameterId::name(id))
}

/// nice-plug's `skew_factor(-1.0)`, 2^-1.
const SKEW_MINUS_1: f64 = 0.5;

fn fraction(id: &str, name: &str, default: f64) -> Parameter {
    Parameter::new(id, name, Unit::Number { decimals: 2 }, 0.0, 1.0, default)
}

/// The parameters, in the plug-in's order: a parameter's place here is its
/// number on an effect slot.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    let algorithms: Vec<&str> = DetectAlgorithm::ALL.iter().map(|a| a.name()).collect();
    let curves: Vec<&str> = VelocityCurve::ALL.iter().map(|c| c.name()).collect();
    alloc::vec![
        Parameter::new(id::THRESHOLD, "Threshold", Unit::Decibels, -60.0, 0.0, -30.0),
        Parameter::new(id::SENSITIVITY, "Sensitivity", Unit::Milliseconds, 0.0, 10.0, 1.0),
        Parameter::new(id::RETRIGGER, "Retrigger", Unit::Milliseconds, 5.0, 200.0, 40.0).with_taper(Taper::Skewed { factor: SKEW_MINUS_1 }),
        Parameter::new(id::NOTE, "Note", Unit::Number { decimals: 0 }, 0.0, 127.0, f64::from(DEFAULT_NOTE)).with_steps(128),
        fraction(id::VELOCITY_MIN, "Vel Min", 0.0),
        fraction(id::VELOCITY_MAX, "Vel Max", 1.0),
        Parameter::toggle(id::LISTEN, "Listen", false),
        Parameter::new(id::SIDECHAIN_HIGH_PASS, "SC HPF", Unit::Hertz, 0.0, 1_000.0, 0.0),
        Parameter::new(id::SIDECHAIN_LOW_PASS, "SC LPF", Unit::Hertz, 0.0, 20_000.0, 0.0),
        Parameter::choice(id::ALGORITHM, "Algorithm", &algorithms),
        Parameter::choice(id::VELOCITY_CURVE, "Curve", &curves),
        fraction(id::DYNAMICS, "Dynamics", 0.5),
    ]
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use parameters::ParameterId;

    use super::*;

    #[test]
    fn every_parameter_keeps_its_rule_and_has_a_unique_id() {
        let all = parameters();
        for p in &all {
            assert_eq!(p.check(), Ok(()), "{:?}", p.id);
        }
        let mut ids: Vec<&ParameterId> = all.iter().map(|p| &p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), all.len(), "an id is repeated");
        assert_eq!(all.len(), PARAMETER_COUNT);
        assert_eq!(position(id::THRESHOLD), Some(0));
        assert_eq!(position(id::DYNAMICS), Some(PARAMETER_COUNT - 1));
        assert_eq!(position("nope"), None);
    }

    #[test]
    fn it_opens_on_the_peak_envelope_playing_a_kick() {
        let all = parameters();
        let at = |name| &all[position(name).unwrap()];
        assert_eq!(at(id::ALGORITHM).text(at(id::ALGORITHM).default), "Peak Env");
        assert_eq!(at(id::NOTE).default, 36.0);
        assert_eq!(at(id::NOTE).step_count(), Some(128));
    }

    #[test]
    fn a_choice_is_read_from_its_index_as_the_plugin_reads_it() {
        for (n, algorithm) in DetectAlgorithm::ALL.iter().enumerate() {
            assert_eq!(DetectAlgorithm::from_index(n), *algorithm);
        }
        for (n, curve) in VelocityCurve::ALL.iter().enumerate() {
            assert_eq!(VelocityCurve::from_index(n), *curve);
        }
        assert_eq!(DetectAlgorithm::from_index(99), DetectAlgorithm::PeakEnvelope);
        assert_eq!(VelocityCurve::from_index(99), VelocityCurve::Linear);
    }
}
