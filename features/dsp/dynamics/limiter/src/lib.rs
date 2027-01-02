//! The brickwall limiter's parameters, as `parameters` describes any
//! processor's. The ids, ranges, units, tapers and defaults are the
//! plug-in's (`plugin-core`'s `fx/limiter.rs`, which builds its nice-plug
//! tree; `dynamics-view`'s `tests/parameters.rs` holds the two equal).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;

use alloc::vec::Vec;

use parameters::{Parameter, ParameterId, Taper, Unit};

/// The parameters' ids, as the plug-in has them (persisted: never change).
pub mod id {
    pub const INPUT: &str = "in_gain";
    pub const CEILING: &str = "ceiling";
    pub const RELEASE: &str = "release";
    pub const CHARACTER: &str = "character";
    pub const TRUE_PEAK: &str = "true_peak";
}

/// How many parameters the limiter has ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = 5;

/// Where parameter `id` is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == ParameterId::name(id))
}

/// The limiter's parameters, in the plug-in's order: a parameter's place
/// here is its number on an effect slot.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    alloc::vec![
        // Gain into the limiter: drives the signal against the ceiling.
        Parameter::new(id::INPUT, "Input", Unit::Decibels, -12.0, 24.0, 0.0),
        // No sample exceeds this.
        Parameter::new(id::CEILING, "Ceiling", Unit::Decibels, -20.0, 0.0, -0.3),
        // Recovery (attack is instant). The plug-in's factor is 0.5 itself,
        // not `skew_factor(0.5)`.
        Parameter::new(id::RELEASE, "Release", Unit::Milliseconds, 5.0, 500.0, 100.0).with_taper(Taper::Skewed { factor: 0.5 }),
        // The ceiling stage: 0 a transparent hard clip, 1 the sine shaper.
        Parameter::new(id::CHARACTER, "Character", Unit::Percent, 0.0, 1.0, 0.5),
        // The ceiling holds between the samples too (dBTP), for a look-ahead
        // of 47 frames. Off, the limiter adds no latency.
        Parameter::toggle(id::TRUE_PEAK, "True Peak", true),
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
        assert_eq!(position(id::INPUT), Some(0));
        assert_eq!(position(id::TRUE_PEAK), Some(4));
        assert_eq!(position("nope"), None);
    }

    #[test]
    fn the_release_travels_on_a_square_root_curve() {
        // nice-plug: normalized = proportion ^ 0.5.
        let release = &parameters()[2];
        let n = release.normalize(128.75).get();
        assert!((n - 0.5).abs() < 1e-9, "{n}");
        assert!((release.plain(Normalized::new(0.5)) - 128.75).abs() < 1e-9);
    }

    #[test]
    fn true_peak_starts_on() {
        assert_eq!(parameters()[4].default, 1.0);
    }
}

/// The mastering insert shares the brickwall's first three controls.
/// Lookahead and fourfold detection are always on.
#[must_use]
pub fn master_parameters() -> Vec<Parameter> {
    ::parameters::described(master_listed(), about::about)
}

/// [`master_parameters`], before what each does is said.
fn master_listed() -> Vec<Parameter> {
    let mut list = parameters();
    list.truncate(3);
    list[1].default = -1.0;
    list.push(Parameter::toggle("match", "Match loudness", false));
    list.push(Parameter::new("width", "Width", Unit::Percent, 0.0, 2.0, 1.0));
    list.push(Parameter::new("mono_bass", "Mono bass", Unit::Hertz, 0.0, 400.0, 0.0));
    list
}
