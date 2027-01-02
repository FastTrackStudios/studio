//! The mic modeller's parameters, as `parameters` describes any
//! processor's, and the tables they're made from: the modelled mics
//! ([`MICS`]), the pattern steps ([`PATTERNS`]), the low-cut switch
//! ([`FILTERS`]), the capsule pairs a model was measured from
//! ([`SOURCES`]) and which mic is heard alone ([`Solo`]). Moved here from
//! `plugin-core`'s `fx/mic.rs` (the tables) and `mic-modeling-dsp` (the
//! solo), so that a face needs no DSP.
//!
//! The ids, names, ranges and defaults are the plug-in's (FTS Mic and FTS
//! Mic 180, `plugin-core`'s `fx/mic.rs` at `6985ad98f`; `mic-modeling-view`'s
//! `tests/parameters.rs` holds the two equal). One difference, of unit
//! only: the plug-in's percent controls run 0 to 100 (mix, pan, width) or
//! −100 to 100 (proximity); here a percent is a fraction, as `parameters`
//! has it (0 to 1, −1 to 1, 0 to 2), so a normalized position is the same
//! on both.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;

use alloc::vec::Vec;

use parameters::{Parameter, Unit};

/// The modelled mics, in the reference's order: a model's file is its name
/// with spaces as underscores.
pub const MICS: [&str; 40] = [
    "LD-47K",
    "LD-49K",
    "LD-67",
    "LD-67 NOS",
    "LD-87 Vintage",
    "LD-87 Modern",
    "LD-87 TK",
    "LD-103",
    "LD-12",
    "LD-251",
    "LD-800",
    "LD-37A",
    "LD-37P",
    "LD-BV1",
    "LD-414 Brass",
    "LD-414 Nylon",
    "LD-414 US",
    "LD-414 T2",
    "LD-563",
    "LD-017T",
    "SD-451",
    "SD-416",
    "RB-4038",
    "RB-77DX Satin",
    "RB-77DX Umber",
    "RB-121",
    "RB-160",
    "DN-57",
    "DN-7",
    "DN-20",
    "DN-409N",
    "DN-409U",
    "DN-421N",
    "DN-421S",
    "DN-421B",
    "DN-12A",
    "DN-12E",
    "Sphere Linear",
    "Sphere Diffuse",
    "Sphere Direct",
];

/// The pattern steps, Omni (0) to Figure-8 (8).
pub const PATTERNS: [&str; 9] = [
    "Omni",
    "Sub-Omni",
    "Wide-Card",
    "Sub-Card",
    "Cardioid",
    "Super-Card",
    "Hyper-Card",
    "Sub-8",
    "Figure-8",
];

/// The low-cut switch: off, then its three positions.
pub const FILTERS: [&str; 4] = ["Off", "Low", "Med", "High"];

/// The capsule pair a model was measured from.
pub const SOURCES: [&str; 2] = ["L22/DLX", "LX"];

/// The mic every other stands in for when its model isn't installed
/// (Mic 1 Type's default, LD-47K).
pub const DEFAULT_MIC: usize = 0;
/// Mic 2 Type's default (LD-67).
pub const DEFAULT_SECOND_MIC: usize = 2;
/// The pattern both mics open on (Cardioid).
pub const DEFAULT_PATTERN: usize = 4;

/// Which mic of a dual pair is heard alone, if either.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Solo {
    Off,
    Mic1,
    Mic2,
}

impl Solo {
    /// The three, in the order of the plug-in's choice.
    pub const ALL: [Solo; 3] = [Solo::Off, Solo::Mic1, Solo::Mic2];

    /// The solo at a choice's index (anything past the last is off, as the
    /// plug-in reads it).
    #[must_use]
    pub fn from_index(index: usize) -> Solo {
        Solo::ALL.get(index).copied().unwrap_or(Solo::Off)
    }

    /// Its name on the choice.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Solo::Off => "Off",
            Solo::Mic1 => "Mic1",
            Solo::Mic2 => "Mic2",
        }
    }
}

/// The parameters' ids, as the plug-in has them (persisted: never change).
pub mod id {
    pub const TYPE_1: &str = "type1";
    pub const PATTERN_1: &str = "pattern1";
    pub const FILTER_1: &str = "filter1";
    pub const AXIS_1: &str = "axis1";
    pub const DUAL: &str = "dual";
    pub const MIX: &str = "mix";
    pub const TYPE_2: &str = "type2";
    pub const PATTERN_2: &str = "pattern2";
    pub const FILTER_2: &str = "filter2";
    pub const AXIS_2: &str = "axis2";
    pub const ALIGN: &str = "align";
    pub const SOLO: &str = "solo";
    pub const PROXIMITY: &str = "proximity";
    pub const OUTPUT: &str = "output";
    pub const PHASE: &str = "phase";
    pub const REAR_TRIM: &str = "rear_trim";
    pub const SWAP: &str = "swap";
    pub const SOURCE: &str = "source";
    pub const STEREO_180: &str = "stereo180";
    pub const LINK: &str = "link";
    pub const PAN: &str = "pan";
    pub const WIDTH: &str = "width";
}

/// How many parameters there are ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = 22;

/// Where parameter `id` is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == parameters::ParameterId::name(id))
}

fn choice(id: &str, name: &str, names: &[&str], default: usize) -> Parameter {
    Parameter {
        default: default as f64,
        ..Parameter::choice(id, name, names)
    }
}

/// The parameters, in the plug-in's order: a parameter's place here is its
/// number on an effect slot.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    let solos: Vec<&str> = Solo::ALL.iter().map(|solo| solo.name()).collect();
    alloc::vec![
        choice(id::TYPE_1, "Mic1 Type", &MICS, DEFAULT_MIC),
        choice(id::PATTERN_1, "Mic1 Pattern", &PATTERNS, DEFAULT_PATTERN),
        choice(id::FILTER_1, "Mic1 Filter", &FILTERS, 0),
        Parameter::new(id::AXIS_1, "Mic1 Axis", Unit::Degrees, 0.0, 180.0, 0.0),
        Parameter::toggle(id::DUAL, "Dual", false),
        Parameter::new(id::MIX, "Mic Mix", Unit::Percent, 0.0, 1.0, 0.0),
        choice(id::TYPE_2, "Mic2 Type", &MICS, DEFAULT_SECOND_MIC),
        choice(id::PATTERN_2, "Mic2 Pattern", &PATTERNS, DEFAULT_PATTERN),
        choice(id::FILTER_2, "Mic2 Filter", &FILTERS, 0),
        Parameter::new(id::AXIS_2, "Mic2 Axis", Unit::Degrees, 0.0, 180.0, 0.0),
        Parameter::new(id::ALIGN, "Mic2 Align", Unit::Other("cm".into()), -2.0, 2.0, 0.0),
        choice(id::SOLO, "Mic Solo", &solos, 0),
        Parameter::new(id::PROXIMITY, "Proximity", Unit::Percent, -1.0, 1.0, 0.0),
        Parameter::new(id::OUTPUT, "Output", Unit::Decibels, -12.0, 12.0, 0.0),
        Parameter::toggle(id::PHASE, "Phase Invert", false),
        Parameter::new(id::REAR_TRIM, "Rear Trim", Unit::Decibels, -6.0, 6.0, 0.0),
        Parameter::toggle(id::SWAP, "Swap Capsules", false),
        choice(id::SOURCE, "Source Mic", &SOURCES, 0),
        Parameter::toggle(id::STEREO_180, "180 Stereo", false),
        Parameter::toggle(id::LINK, "Mic Link", true),
        Parameter::new(id::PAN, "Mic Pan", Unit::Percent, -1.0, 1.0, 0.0),
        Parameter::new(id::WIDTH, "Stereo Width", Unit::Percent, 0.0, 2.0, 1.0),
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
        assert_eq!(position(id::TYPE_1), Some(0));
        assert_eq!(position(id::WIDTH), Some(PARAMETER_COUNT - 1));
        assert_eq!(position("nope"), None);
    }

    #[test]
    fn the_mics_open_on_a_47_and_a_67_both_cardioid() {
        let all = parameters();
        let text = |at: &str| {
            let p = &all[position(at).unwrap()];
            p.text(p.default)
        };
        assert_eq!((text(id::TYPE_1), text(id::TYPE_2)), ("LD-47K".into(), "LD-67".into()));
        assert_eq!((text(id::PATTERN_1), text(id::PATTERN_2)), ("Cardioid".into(), "Cardioid".into()));
        assert_eq!(all[position(id::TYPE_1).unwrap()].step_count(), Some(40));
    }

    #[test]
    fn a_solo_is_read_from_its_index_and_named_as_the_choice_names_it() {
        for (n, solo) in Solo::ALL.iter().enumerate() {
            assert_eq!(Solo::from_index(n), *solo);
        }
        assert_eq!(Solo::from_index(9), Solo::Off);
        assert_eq!(Solo::Mic2.name(), "Mic2");
    }
}
