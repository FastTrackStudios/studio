//! The delay's parameters, as `parameters` describes any processor's, and
//! the tables they're made from: the profiles (the delays a person picks,
//! [`profiles`]) and the engines behind them ([`DelayStyle`], [`Family`]),
//! moved here from `delay-dsp` so that a face needs no DSP.
//!
//! The ids, ranges, units, tapers and defaults are the plug-in's
//! (`plugin-core`'s `fx/delay.rs` at `740348db8`; `delay-view`'s
//! `tests/parameters.rs` holds the two equal). Like the reverb, the delay is
//! a stack of up to [`MAX_STAGES`]: [`parameters`] is one stage's, under
//! stage 1's ids, and [`stage_id`] names stage *n*'s.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod profiles;
mod style;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use parameters::{Parameter, Taper, Unit};

pub use self::style::{DelayStyle, Family};

/// How many stages the delay stack holds.
pub const MAX_STAGES: usize = 8;
/// The delay times' range, ms.
pub const MIN_TIME_MS: f64 = 1.0;
pub const MAX_TIME_MS: f64 = 4000.0;
/// How many note values a synced time picks from (`dsp_core::time::MusicalTime::COUNT`;
/// `delay-dsp`'s tests hold them equal).
pub const NOTE_VALUES: u32 = 21;
/// The note value both times start at: an eighth, as an index into
/// `dsp_core::time::MusicalTime::ALL`. A new delay plays it from the start
/// (`time_sync` is on).
///
/// Before, a new delay opened in milliseconds with a dotted eighth waiting
/// (10). A saved delay that leaves these values out is one of those:
/// `signal`'s `delay_times` keeps its times.
pub const DEFAULT_NOTE: u32 = 9;
/// The profile a new delay opens on.
pub const DEFAULT_PROFILE: &str = "digital";

/// The parameters' ids, as the plug-in has them (persisted: never change).
pub mod id {
    pub const PROFILE: &str = "profile";
    pub const TIME_LEFT: &str = "time_l";
    pub const TIME_RIGHT: &str = "time_r";
    pub const TIME_SYNC: &str = "time_sync";
    pub const NOTE_LEFT: &str = "div_l";
    pub const NOTE_RIGHT: &str = "div_r";
    pub const LINK: &str = "link";
    pub const FEEDBACK: &str = "feedback";
    pub const TONE: &str = "tone";
    pub const DRIVE: &str = "drive";
    pub const WOW: &str = "wow";
    pub const FLUTTER: &str = "flutter";
    pub const DUCK: &str = "duck";
    pub const MIX: &str = "mix";
    pub const CHARACTER_A: &str = "chara";
    pub const CHARACTER_B: &str = "charb";
}

/// Stage `stage`'s (0 is the first) id for parameter `id`.
#[must_use]
pub fn stage_id(stage: usize, id: &str) -> String {
    if stage == 0 { String::from(id) } else { format!("s{}_{id}", stage + 1) }
}

/// nice-plug's `skew_factor(-1.6)`, 2^-1.6.
const SKEW_MINUS_1_6: f64 = 0.329_876_977_693_223_6;

fn percent(id: &str, name: &str, default: f64) -> Parameter {
    Parameter::new(id, name, Unit::Percent, 0.0, 1.0, default)
}

fn time(id: &str, name: &str) -> Parameter {
    Parameter::new(id, name, Unit::Milliseconds, MIN_TIME_MS, MAX_TIME_MS, 375.0).with_taper(Taper::Skewed { factor: SKEW_MINUS_1_6 })
}

fn note(id: &str, name: &str) -> Parameter {
    Parameter::new(id, name, Unit::Number { decimals: 0 }, 0.0, f64::from(NOTE_VALUES - 1), f64::from(DEFAULT_NOTE)).with_steps(NOTE_VALUES)
}

/// How many parameters one stage has ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = 16;

/// Where parameter `id` (stage 1's) is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == parameters::ParameterId::name(id))
}

/// One stage's parameters, under stage 1's ids, in the plug-in's order: a
/// parameter's place here is its number on an effect slot.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    let names: Vec<&str> = profiles::PROFILES.iter().map(|p| p.name).collect();
    let default_profile = profiles::profile_index(DEFAULT_PROFILE).unwrap_or(0);
    alloc::vec![
        Parameter {
            default: default_profile as f64,
            ..Parameter::choice(id::PROFILE, "Space", &names)
        },
        time(id::TIME_LEFT, "Time L"),
        time(id::TIME_RIGHT, "Time R"),
        Parameter::toggle(id::TIME_SYNC, "Time Sync", true),
        note(id::NOTE_LEFT, "Time L Div"),
        note(id::NOTE_RIGHT, "Time R Div"),
        Parameter::toggle(id::LINK, "Link", true),
        Parameter::new(id::FEEDBACK, "Feedback", Unit::Percent, 0.0, 1.1, 0.35),
        percent(id::TONE, "Tone", 0.5),
        percent(id::DRIVE, "Drive", 0.0),
        percent(id::WOW, "Wow", 0.0),
        percent(id::FLUTTER, "Flutter", 0.0),
        percent(id::DUCK, "Duck", 0.0),
        percent(id::MIX, "Mix", 0.35),
        percent(id::CHARACTER_A, "Character A", 0.5),
        percent(id::CHARACTER_B, "Character B", 0.5),
    ]
}

#[cfg(test)]
mod tests {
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
        assert_eq!(ids.len(), all.len());
        assert_eq!(all.len(), PARAMETER_COUNT);
        assert_eq!(position(id::PROFILE), Some(0));
        assert_eq!(position(id::MIX), Some(13));
        assert_eq!(position(id::CHARACTER_B), Some(PARAMETER_COUNT - 1));
        assert_eq!(position("nope"), None);
    }

    #[test]
    fn the_space_is_a_choice_of_every_profile_opening_on_digital() {
        let space = &parameters()[0];
        assert_eq!(space.step_count(), Some(profiles::PROFILES.len() as u32));
        assert_eq!(profiles::PROFILES[space.default as usize].id, DEFAULT_PROFILE);
    }

    #[test]
    fn stages_are_named_as_the_plugin_names_them() {
        assert_eq!((stage_id(0, id::MIX), stage_id(2, id::MIX)), (String::from("mix"), String::from("s3_mix")));
    }

    #[test]
    fn every_style_has_a_family_and_back() {
        for family in Family::ALL {
            assert!(family.styles().all(|style| style.family() == family));
        }
        for i in 0..DelayStyle::COUNT {
            assert_eq!(DelayStyle::from_index(i).to_index(), i);
        }
    }
}
