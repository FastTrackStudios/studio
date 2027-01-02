//! The sampler's parameters, as `parameters` describes any processor's:
//! what a slot holding `fts:sampler` numbers, what a face draws and what
//! automation moves. They're how it plays, not what: the instrument is
//! data (the slot's state names its `library.styx`), never a parameter.
//!
//! Old Studio's sampler plug-in had none (its `SamplerParams {}` at
//! `6985ad98f`; patch, attack and release came from a per-machine config).
//! These are `sampler-bank`'s playback controls (`Playback`): its block's
//! gain and balance (`block.rs`: the same pan law), `sampler-dsp`'s tuning
//! (`SampleEngine::set_tune`, within its voices' two-octave bend limit)
//! and its sustain attack and release (`set_attack_frames`,
//! `set_release_frames`: the attack is a connected sustain's, the CSS
//! attack parameter; a fresh note plays its recording's own onset). The ranges are new, chosen here: gain `block.rs`'s
//! "typical −60 … +12", attack and release generous for strings, their
//! starting values the old plug-in's development patch's (20 ms, 400 ms).
//! A library authors its own envelope (Cinematic Studio Strings: a 198 ms
//! bloom, a 400 ms release), so [`id::ENVELOPE`] says whose is played: the
//! library's (the default, so a slot with no values plays the library as
//! it ships) or the one set here.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;

use alloc::vec::Vec;

use parameters::{Parameter, Taper, Unit};

/// Gain into the mix, dB.
pub const MIN_GAIN_DB: f64 = -60.0;
pub const MAX_GAIN_DB: f64 = 12.0;
/// The widest transposition, semitones: `sampler-dsp`'s voices bend no
/// further than a quarter or four times their pitch.
pub const MAX_TUNE_ST: f64 = 24.0;
/// The longest attack and release, ms.
pub const MAX_ATTACK_MS: f64 = 2_000.0;
pub const MAX_RELEASE_MS: f64 = 5_000.0;

/// Whose envelope is played: [`id::ENVELOPE`]'s choices.
pub const ENVELOPE_LABELS: &[&str] = &["Library", "Set"];

/// The parameters' ids (persisted: never change).
pub mod id {
    pub const GAIN: &str = "gain";
    pub const PAN: &str = "pan";
    pub const TUNE: &str = "tune";
    pub const FINE_TUNE: &str = "fine_tune";
    pub const ENVELOPE: &str = "envelope";
    pub const ATTACK: &str = "attack";
    pub const RELEASE: &str = "release";
}

/// Each parameter's number: its place in [`parameters`].
pub mod number {
    pub const GAIN: u32 = 0;
    pub const PAN: u32 = 1;
    pub const TUNE: u32 = 2;
    pub const FINE_TUNE: u32 = 3;
    pub const ENVELOPE: u32 = 4;
    pub const ATTACK: u32 = 5;
    pub const RELEASE: u32 = 6;
}

/// How many parameters the sampler has ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = 7;

/// Where parameter `id` is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == parameters::ParameterId::name(id))
}

/// nice-plug's usual time knob (`skew_factor(-1)`).
const TIME_SKEW: f64 = 0.5;

/// The sampler's parameters, in order: a parameter's place here is its
/// number on an effect slot.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    alloc::vec![
        Parameter::new(id::GAIN, "Gain", Unit::Decibels, MIN_GAIN_DB, MAX_GAIN_DB, 0.0),
        Parameter::new(id::PAN, "Pan", Unit::Number { decimals: 2 }, -1.0, 1.0, 0.0),
        Parameter::new(id::TUNE, "Tune", Unit::Semitones, -MAX_TUNE_ST, MAX_TUNE_ST, 0.0).with_steps(2 * MAX_TUNE_ST as u32 + 1),
        Parameter::new(id::FINE_TUNE, "Fine Tune", Unit::Semitones, -1.0, 1.0, 0.0),
        Parameter::choice(id::ENVELOPE, "Envelope", ENVELOPE_LABELS),
        Parameter::new(id::ATTACK, "Attack", Unit::Milliseconds, 0.0, MAX_ATTACK_MS, 20.0).with_taper(Taper::Skewed { factor: TIME_SKEW }),
        Parameter::new(id::RELEASE, "Release", Unit::Milliseconds, 0.0, MAX_RELEASE_MS, 400.0)
            .with_taper(Taper::Skewed { factor: TIME_SKEW }),
    ]
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use parameters::{Normalized, ParameterId};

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
        assert_eq!(position("library"), None, "the instrument is data, not a parameter");
    }

    #[test]
    fn each_parameter_sits_at_its_number() {
        let numbered = [
            (id::GAIN, number::GAIN),
            (id::PAN, number::PAN),
            (id::TUNE, number::TUNE),
            (id::FINE_TUNE, number::FINE_TUNE),
            (id::ENVELOPE, number::ENVELOPE),
            (id::ATTACK, number::ATTACK),
            (id::RELEASE, number::RELEASE),
        ];
        assert_eq!(numbered.len(), PARAMETER_COUNT);
        for (id, number) in numbered {
            assert_eq!(position(id), Some(number as usize), "{id}");
        }
    }

    #[test]
    fn a_slot_with_no_values_plays_the_library_as_it_ships() {
        let all = parameters();
        let envelope = &all[number::ENVELOPE as usize];
        assert_eq!(envelope.text(envelope.default), "Library");
        for at in [number::GAIN, number::PAN, number::TUNE, number::FINE_TUNE] {
            assert_eq!(
                all[at as usize].default, 0.0,
                "{:?} starts where nothing changes",
                all[at as usize].id
            );
        }
    }

    #[test]
    fn the_tune_steps_in_whole_semitones_across_four_octaves() {
        let tune = &parameters()[number::TUNE as usize];
        assert_eq!(tune.step_count(), Some(49));
        assert_eq!(tune.plain(Normalized::new(0.5)), 0.0);
        assert_eq!(tune.plain(Normalized::new(0.51)), 0.0);
        assert_eq!(tune.plain(Normalized::new(1.0)), 24.0);
    }
}
