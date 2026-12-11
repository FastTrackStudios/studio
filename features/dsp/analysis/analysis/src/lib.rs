//! The analysis family's one setting a person changes: how drum hits are
//! found (old `HITS_SETTINGS`, kept in `<config>/fts/hit-detect.json`), as
//! parameters `parameters` describes, and [`Trust`], which input a piece's
//! hits come from, moved here from `hits-dsp`.
//!
//! The family is analysis only: `analysis-dsp` measures renders against a
//! reference (null, loudness, decay), `hits-dsp` finds a kit's hits once
//! over its recordings, and `pitch-detection-dsp` reads a take's notes for
//! the pitch editor. Each reads a whole recording and answers values (hit
//! markers, notes, measures) that become ordinary actions; nothing of them
//! is heard in real time, so none has an engine. (What finds hits live is
//! `drum-trigger`, which has one.) `analysis-dsp` and
//! `pitch-detection-dsp` have no setting a person picks today: their
//! configurations are called with their defaults, so nothing of theirs is
//! here.
//!
//! The ids are `HITS_SETTINGS`'s argument names (6985ad98f's
//! `actions.json`) and the defaults `hits-dsp`'s (its tests hold the two
//! equal). Old Studio gave the numbers no ranges; the ranges here are new:
//! wide enough for every value the defaults and the old benches used.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;

use parameters::{Parameter, Taper, Unit};

/// Which source a piece's hits come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trust {
    /// The trigger when it is working, else the mic alone.
    #[default]
    Auto,
    /// The trigger, even when it disagrees with its mic.
    Trigger,
    /// The mic alone, whatever the trigger says.
    Mic,
}

impl Trust {
    /// Every one, in the order of the choice.
    pub const ALL: [Trust; 3] = [Trust::Auto, Trust::Trigger, Trust::Mic];

    /// The one at a choice's index (anything else is Auto).
    #[must_use]
    pub fn from_index(index: usize) -> Trust {
        Trust::ALL.get(index).copied().unwrap_or(Trust::Auto)
    }

    /// Its name, as `HITS_SETTINGS` spells it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Trust::Auto => "Auto",
            Trust::Trigger => "Trigger",
            Trust::Mic => "Mic",
        }
    }
}

/// The parameters' ids: `HITS_SETTINGS`'s argument names.
pub mod id {
    pub const TRUST: &str = "trust";
    pub const THRESHOLD: &str = "threshold_db";
    pub const CREST: &str = "crest_db";
    pub const RETRIGGER: &str = "retrig_ms";
    pub const TRIGGER_UNDER: &str = "trigger_under_db";
}

/// A threshold at or above this fits each mic to its trigger instead of
/// gating every mic at one level.
pub const FIT_EACH_MIC_DB: f64 = 0.0;

/// How many parameters there are ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = 5;

/// Where parameter `id` is in [`parameters`].
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == parameters::ParameterId::name(id))
}

/// nice-plug's `skew_factor(-1.0)`, 2^-1: the usual time knob.
const SKEW_MINUS_1: f64 = 0.5;

/// The hit detector's settings.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    let trusts: Vec<&str> = Trust::ALL.iter().map(|t| t.name()).collect();
    alloc::vec![
        Parameter::choice(id::TRUST, "Trust", &trusts),
        Parameter::new(id::THRESHOLD, "Threshold", Unit::Decibels, -80.0, FIT_EACH_MIC_DB, FIT_EACH_MIC_DB),
        Parameter::new(id::CREST, "Crest", Unit::Decibels, 0.0, 24.0, 5.0),
        Parameter::new(id::RETRIGGER, "Retrigger", Unit::Milliseconds, 5.0, 200.0, 40.0).with_taper(Taper::Skewed { factor: SKEW_MINUS_1 }),
        Parameter::new(id::TRIGGER_UNDER, "Trigger Floor", Unit::Decibels, 0.0, 60.0, 24.0),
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
        assert_eq!(ids.len(), all.len());
        assert_eq!(all.len(), PARAMETER_COUNT);
        assert_eq!(position(id::TRUST), Some(0));
        assert_eq!(position("nope"), None);
    }

    #[test]
    fn it_trusts_the_trigger_where_it_works_and_fits_each_mic() {
        let all = parameters();
        let trust = &all[position(id::TRUST).unwrap()];
        assert_eq!(trust.text(trust.default), "Auto");
        assert!(all[position(id::THRESHOLD).unwrap()].default >= FIT_EACH_MIC_DB);
    }

    #[test]
    fn a_trust_is_read_from_its_index() {
        for (n, trust) in Trust::ALL.iter().enumerate() {
            assert_eq!(Trust::from_index(n), *trust);
        }
        assert_eq!(Trust::from_index(7), Trust::Auto);
        assert_eq!(Trust::default(), Trust::Auto);
    }
}
