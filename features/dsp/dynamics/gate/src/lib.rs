//! The drum gate's parameters, as `parameters` describes any processor's,
//! and the table they're made from: the drum sources it is voiced for
//! ([`Mode`], moved here from `dynamics-dsp`'s `gate`, which keeps each
//! mode's filters).
//!
//! The parameters are `dynamics-dsp`'s `DrumGate` controls. The first four
//! are the gate block's (`plugin-processors`' `gate.rs`, whose table is
//! built from the [`Knob`]s here); debleed, ghost and output, which the
//! block leaves at their defaults, follow, with old Studio's FTS Gate
//! plug-in's ids (`crates/studio-engine/dsp/effects/models/gate/src/lib.rs`
//! at `6985ad98f`, `DrumParams`) and `DrumGate`'s ranges.
//!
//! Then the plug-in's own controls, with its ids, ranges, tapers and
//! defaults (`GateParams`): its [`Style`] (Classic, the default as it was
//! the plug-in's, or Drum: the controls above), and the Classic style's
//! key (the input, or the sidechain: the gate's `key` input), attack,
//! hold, release, range (attenuation, 0 to 90 dB: the Drum style's floor
//! is Reduction) and hysteresis; and the Drum style's sidechain switch.
//! The Classic style is `dynamics-dsp`'s classic gate (the vocal leveler's
//! gate stage, as the plug-in reused it). Its threshold is the one above,
//! over this contract's −70 to 0 dB (the plug-in's went to −80).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;

use alloc::vec::Vec;

use parameters::{Parameter, ParameterId, Taper, Unit};

/// The parameters' ids (persisted: never change).
pub mod id {
    pub const THRESHOLD: &str = "threshold";
    pub const REDUCTION: &str = "reduction";
    pub const LENGTH: &str = "length";
    pub const MODE: &str = "mode";
    pub const DEBLEED: &str = "debleed";
    pub const GHOST: &str = "ghost";
    pub const OUTPUT: &str = "output";
    pub const STYLE: &str = "style";
    pub const KEY: &str = "key";
    pub const ATTACK: &str = "attack";
    pub const HOLD: &str = "hold";
    pub const RELEASE: &str = "release";
    pub const RANGE: &str = "range";
    pub const HYSTERESIS: &str = "hysteresis";
    pub const SIDECHAIN: &str = "sidechain";
}

/// The plug-in's two styles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    /// Threshold, attack, hold, release, range and hysteresis, keyed by the
    /// input or the sidechain: the plug-in's default.
    #[default]
    Classic,
    /// The drum gate: a source mode with look-ahead, Length, Ghost, de-bleed.
    Drum,
}

impl Style {
    /// The style a choice's index picks: out of range is Classic.
    #[must_use]
    pub fn from_index(index: usize) -> Style {
        if index == 1 { Style::Drum } else { Style::Classic }
    }
}

/// The styles' names, in the `style` parameter's order (the plug-in's).
pub const STYLE_NAMES: [&str; 2] = ["Classic", "Drum"];
/// What keys the Classic style: the input, or the sidechain (the plug-in's `Key`).
pub const KEY_NAMES: [&str; 2] = ["Input", "Sidechain"];

/// nice-plug's `skew_factor(-2.0)`: 2⁻².
const SKEW_MINUS_2: f64 = 0.25;

/// A continuous control's numbers: one place for them, which both this
/// contract's [`parameters`] and the gate block's table are built from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knob {
    pub id: &'static str,
    pub name: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

/// Open threshold, dBFS of the key's peak.
pub const THRESHOLD: Knob = Knob {
    id: id::THRESHOLD,
    name: "Threshold",
    min: -70.0,
    max: 0.0,
    default: -30.0,
};
/// Closed-gate gain, dB.
pub const REDUCTION: Knob = Knob {
    id: id::REDUCTION,
    name: "Reduction",
    min: -80.0,
    max: 0.0,
    default: -80.0,
};
/// Release from full open to the reduction floor, ms.
pub const LENGTH: Knob = Knob {
    id: id::LENGTH,
    name: "Length",
    min: 50.0,
    max: 2000.0,
    default: 300.0,
};
/// HF de-bleed amount.
pub const DEBLEED: Knob = Knob {
    id: id::DEBLEED,
    name: "Debleed",
    min: -100.0,
    max: 100.0,
    default: 0.0,
};
/// Output gain, dB.
pub const OUTPUT: Knob = Knob {
    id: id::OUTPUT,
    name: "Output",
    min: -48.0,
    max: 6.0,
    default: 0.0,
};

/// Drum source the gate is voiced for — the reference's four modes.
///
/// A mode is a bundle of fixed constants (no stored knob values): the
/// look-ahead (here: it is the gate's latency), and in `dynamics-dsp` the
/// detector's key filter and the de-bleed crossover.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// 5 ms look-ahead, key low-pass 1 kHz, crossover 500 Hz.
    #[default]
    Kick,
    /// 1.5 ms look-ahead, key band-pass 130 Hz–1 kHz, crossover 1 kHz.
    SnareTop,
    /// 5 ms look-ahead, key band-pass 130 Hz–1 kHz, crossover 500 Hz.
    SnareBottom,
    /// 5 ms look-ahead, key band-pass 130 Hz–1 kHz, crossover 500 Hz.
    Toms,
}

impl Mode {
    /// All modes, in the reference's parameter order.
    pub const ALL: [Self; 4] = [Self::Kick, Self::SnareTop, Self::SnareBottom, Self::Toms];

    /// Display name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Kick => "Kick",
            Self::SnareTop => "Snare Top",
            Self::SnareBottom => "Snare Bottom",
            Self::Toms => "Toms",
        }
    }

    /// Look-ahead in milliseconds (the latency the gate reports).
    #[must_use]
    pub const fn lookahead_ms(self) -> f64 {
        match self {
            Self::SnareTop => 1.5,
            Self::Kick | Self::SnareBottom | Self::Toms => 5.0,
        }
    }

    /// The mode a choice's index picks: out of range is the kick.
    #[must_use]
    pub fn from_index(index: usize) -> Mode {
        Mode::ALL.get(index).copied().unwrap_or_default()
    }
}

/// The modes' names, in the `mode` parameter's order.
pub const MODE_NAMES: [&str; 4] = [Mode::ALL[0].name(), Mode::ALL[1].name(), Mode::ALL[2].name(), Mode::ALL[3].name()];

/// Longest look-ahead of any mode, ms (sizes the delay line).
pub const MAX_LOOKAHEAD_MS: f64 = 5.0;

fn knob(knob: &Knob, unit: Unit) -> Parameter {
    Parameter::new(knob.id, knob.name, unit, knob.min, knob.max, knob.default)
}

/// How many parameters the gate has ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = 15;

/// Where parameter `id` is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == ParameterId::name(id))
}

/// The gate's parameters, the block's four first, then the drum gate's
/// other three, then the plug-in's style and Classic controls: a
/// parameter's place here is its number on an effect slot.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    alloc::vec![
        knob(&THRESHOLD, Unit::Decibels),
        knob(&REDUCTION, Unit::Decibels),
        knob(&LENGTH, Unit::Milliseconds),
        Parameter::choice(id::MODE, "Mode", &MODE_NAMES),
        knob(&DEBLEED, Unit::Number { decimals: 0 }),
        Parameter::toggle(id::GHOST, "Ghost", false),
        knob(&OUTPUT, Unit::Decibels),
        Parameter::choice(id::STYLE, "Style", &STYLE_NAMES),
        Parameter::choice(id::KEY, "Key", &KEY_NAMES),
        Parameter::new(id::ATTACK, "Attack", Unit::Milliseconds, 0.01, 50.0, 0.5).with_taper(Taper::Skewed { factor: SKEW_MINUS_2 }),
        Parameter::new(id::HOLD, "Hold", Unit::Milliseconds, 0.0, 500.0, 10.0),
        Parameter::new(id::RELEASE, "Release", Unit::Milliseconds, 5.0, 2000.0, 100.0).with_taper(Taper::Skewed { factor: SKEW_MINUS_2 }),
        Parameter::new(id::RANGE, "Range", Unit::Decibels, 0.0, 90.0, 90.0),
        Parameter::new(id::HYSTERESIS, "Hysteresis", Unit::Decibels, 0.0, 12.0, 4.0),
        Parameter::toggle(id::SIDECHAIN, "Sidechain", false),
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
        let mut ids: Vec<&ParameterId> = all.iter().map(|p| &p.id).collect();
        for p in &all {
            assert_eq!(p.check(), Ok(()), "{:?}", p.id);
        }
        let count = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), count, "an id is repeated");
        assert_eq!(count, PARAMETER_COUNT);
        assert_eq!(position(id::THRESHOLD), Some(0));
        assert_eq!(position(id::MODE), Some(3));
        assert_eq!(position(id::OUTPUT), Some(6));
        assert_eq!(position("nope"), None);
    }

    #[test]
    fn the_mode_is_a_choice_of_the_four_sources_opening_on_the_kick() {
        let mode = &parameters()[3];
        assert_eq!(mode.step_count(), Some(4));
        assert_eq!(mode.text(mode.default), "Kick");
        assert_eq!(mode.text(1.0), "Snare Top");
        assert_eq!(Mode::from_index(3), Mode::Toms);
        assert_eq!(Mode::from_index(9), Mode::Kick);
    }

    #[test]
    fn the_longest_lookahead_is_the_longest_modes() {
        let longest = Mode::ALL.iter().map(|m| m.lookahead_ms()).fold(0.0, f64::max);
        assert_eq!(longest, MAX_LOOKAHEAD_MS);
        assert_eq!(Mode::SnareTop.lookahead_ms(), 1.5);
    }

    #[test]
    fn every_knob_starts_inside_its_range() {
        for knob in [THRESHOLD, REDUCTION, LENGTH, DEBLEED, OUTPUT] {
            assert!(knob.min < knob.max && (knob.min..=knob.max).contains(&knob.default), "{}", knob.id);
        }
    }
}
