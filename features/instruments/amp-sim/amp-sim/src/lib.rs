//! The amp simulator: an amp capture, then a cabinet. What a slot holding
//! `fts:amp-sim` numbers (its parameters) and what its state names (its
//! [`Rig`]).
//!
//! The models are selected by data, not parameters: an amp is a NAM
//! capture and a cabinet an impulse response, both files the slot's state
//! names. `amp-sim-dsp` has no circuit model ("amps are captures only"), so
//! a model has no knobs of its own: its gain, tone and voicing are the
//! capture's. Its parameters are the trims around the amp, the `nam`
//! contract's (the same ids, ranges and defaults: one table, not two).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

use parameters::Parameter;
use serde::{Deserialize, Serialize};

/// What an amp simulator plays: a slot's state, as JSON
/// (`{"amp": "…/clean.nam", "cab": "…/2x12.wav"}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rig {
    /// The amp: a `.nam` capture's path; empty while none is chosen (its
    /// cabinet may have been first).
    #[serde(default)]
    pub amp: String,
    /// The cabinet: an impulse response's path (`.wav`), or none (the amp
    /// straight, as a capture of an amp and its cabinet together wants).
    #[serde(default)]
    pub cab: Option<String>,
}

/// The parameters' ids: the amp's trims, as `nam` names them.
pub mod id {
    pub const INPUT: &str = nam::id::INPUT;
    pub const OUTPUT: &str = nam::id::OUTPUT;
}

/// Each parameter's number: its place in [`parameters`].
pub mod number {
    pub const INPUT: u32 = nam::number::INPUT;
    pub const OUTPUT: u32 = nam::number::OUTPUT;
}

/// How many parameters the amp simulator has ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = nam::PARAMETER_COUNT;

/// Where parameter `id` is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    nam::position(id)
}

/// The amp simulator's parameters: its amp's trims (`nam::parameters`).
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    nam::parameters()
}

/// The cabinet on its own: Signal's `cab` block (`fts:cab`), an impulse
/// response the block's asset names, played as it is, and its one control.
/// Its ids and range are `signal-dsp`'s cab block's (`blocks/cab.rs`;
/// `studio-engine`'s tests hold the two equal).
pub mod cab {
    use alloc::vec::Vec;

    use parameters::{Parameter, Unit};

    /// The processor id a block names it by.
    pub const PROCESSOR: &str = "fts:cab";

    /// Its parameters' ids.
    pub mod id {
        pub const LEVEL: &str = "level";
    }

    /// Its parameters: the level after the cabinet.
    #[must_use]
    pub fn parameters() -> Vec<Parameter> {
        alloc::vec![Parameter::new(id::LEVEL, "Level", Unit::Decibels, -24.0, 24.0, 0.0).with_about("Level after the cabinet.")]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cabinet_has_its_level_and_nothing_else() {
        let level = cab::parameters();
        assert_eq!(level.len(), 1);
        assert_eq!((level[0].min, level[0].max, level[0].default), (-24.0, 24.0, 0.0));
        assert!(level[0].check().is_ok());
    }

    #[test]
    fn its_parameters_are_the_amps_trims() {
        assert_eq!(parameters(), nam::parameters());
        assert_eq!(parameters().len(), PARAMETER_COUNT);
        assert_eq!(position(id::OUTPUT), Some(number::OUTPUT as usize));
        assert_eq!(position("cab"), None, "the cabinet is data, not a parameter");
    }

    #[test]
    fn a_rig_is_an_amp_and_maybe_a_cabinet() {
        let rig = Rig {
            amp: "clean.nam".into(),
            cab: Some("2x12.wav".into()),
        };
        let text = serde_json::to_string(&rig).expect("a rig writes");
        assert_eq!(text, r#"{"amp":"clean.nam","cab":"2x12.wav"}"#);
        assert_eq!(serde_json::from_str::<Rig>(&text).expect("and reads back"), rig);
        let first: Rig = serde_json::from_str(r#"{"cab":"2x12.wav"}"#).expect("a cabinet chosen before its amp");
        assert_eq!((first.amp.as_str(), first.cab.as_deref()), ("", Some("2x12.wav")));
        let bare: Rig = serde_json::from_str(r#"{"amp":"lead.nam"}"#).expect("a rig without a cabinet");
        assert_eq!(bare.cab, None);
    }
}
