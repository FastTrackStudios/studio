//! The pitch shifter's parameters, as `parameters` describes any
//! processor's, and the algorithms behind it ([`Algorithm`], moved here from
//! `pitch-dsp`'s `chain` so that a face needs no DSP).
//!
//! The ids, names, ranges and defaults are old Studio's FTS Pitch plug-in's
//! (`crates/studio-engine/plugins/fx/pitch/src/lib.rs` at `6985ad98f`):
//! a coarse shift in semitones, a fine one in cents, one of four engines,
//! the mix and an output trim. The rewrite's `plugin-core` has no pitch
//! tree, so nothing pins them to a nice-plug tree yet.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;

use alloc::vec::Vec;

use parameters::{Parameter, Unit};

/// The parameters' ids, as the plug-in has them (persisted: never change).
pub mod id {
    pub const SEMITONES: &str = "semitones";
    pub const CENTS: &str = "cents";
    pub const ENGINE: &str = "algo";
    pub const MIX: &str = "mix";
    pub const OUTPUT: &str = "output";
}

/// The coarse shift's range, semitones (the chain clamps the sum to it too).
pub const MAX_SEMITONES: f64 = 24.0;
/// The fine shift's range, cents.
pub const MAX_CENTS: f64 = 100.0;
/// The output trim's range, dB.
pub const MAX_OUTPUT_DB: f64 = 24.0;

/// The engines the shifter offers, in the plug-in's order: a position in
/// this list is the `algo` parameter's value.
///
/// The last three are octaves only (a shift to the nearest octave), with
/// no latency: a bass rig's sub (the polyphonic octave, an OC-2 style
/// divider, a tracking PLL). Appended, so the first four keep their places.
pub const ENGINES: [Algorithm; 7] = [
    Algorithm::Psola,
    Algorithm::Wsola,
    Algorithm::Granular,
    Algorithm::Spectral,
    Algorithm::PolyOctave,
    Algorithm::FreqDivider,
    Algorithm::Pll,
];
/// Their names, as the plug-in shows them.
pub const ENGINE_NAMES: [&str; 7] = [
    "PSOLA",
    "WSOLA",
    "Granular",
    "Spectral",
    "Poly Octave",
    "Octave Divider",
    "Sub (PLL)",
];
/// The engine a new shifter opens on: Spectral (polyphonic, no grain warble).
pub const DEFAULT_ENGINE: usize = 3;

/// How many parameters there are ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = 5;

/// Where parameter `id` is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == parameters::ParameterId::name(id))
}

/// The engine at `algo`'s plain value (the plug-in's: anything out of range
/// is PSOLA).
#[must_use]
pub fn engine(algo: f64) -> Algorithm {
    // Nearest, without `round` (not in `core`).
    let at = algo + 0.5;
    if at >= 0.0 && at < ENGINES.len() as f64 {
        ENGINES[at as usize]
    } else {
        Algorithm::Psola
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
    alloc::vec![
        Parameter::new(id::SEMITONES, "Semitones", Unit::Semitones, -MAX_SEMITONES, MAX_SEMITONES, 0.0).with_steps(49),
        Parameter::new(
            id::CENTS,
            "Fine",
            Unit::Other(alloc::string::String::from("ct")),
            -MAX_CENTS,
            MAX_CENTS,
            0.0
        ),
        Parameter {
            default: DEFAULT_ENGINE as f64,
            ..Parameter::choice(id::ENGINE, "Engine", &ENGINE_NAMES)
        },
        Parameter::new(id::MIX, "Mix", Unit::Percent, 0.0, 1.0, 1.0),
        Parameter::new(id::OUTPUT, "Output", Unit::Decibels, -MAX_OUTPUT_DB, MAX_OUTPUT_DB, 0.0),
    ]
}

/// The interval `engine` plays when it is asked for `semitones`: most play
/// it as it is, some the octave it is nearest to, two of them only down.
#[must_use]
pub fn plays(engine: Algorithm, semitones: f64) -> f64 {
    match engine {
        Algorithm::PolyOctave if semitones <= -18.0 => -24.0,
        Algorithm::PolyOctave if semitones < 0.0 => -12.0,
        Algorithm::PolyOctave if semitones < 18.0 => 12.0,
        Algorithm::PolyOctave => 24.0,
        Algorithm::FreqDivider | Algorithm::Pll if semitones < -18.0 => -24.0,
        Algorithm::FreqDivider | Algorithm::Pll if semitones < -6.0 => -12.0,
        Algorithm::FreqDivider | Algorithm::Pll => 0.0,
        _ => semitones.clamp(-MAX_SEMITONES, MAX_SEMITONES),
    }
}

/// Which pitch shifting algorithm to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Algorithm {
    /// Analog-style frequency divider. 0 latency, synthy character.
    /// Only supports exact octave shifts (−12 or −24 semitones).
    /// Other values are clamped to the nearest octave.
    FreqDivider,
    /// PLL tracking oscillator. 0 latency, warmer sub.
    /// Only supports exact octave shifts (−12 or −24 semitones).
    /// Other values are clamped to the nearest octave.
    Pll,
    /// Granular fixed-ratio. ~1024 sample latency, natural tone.
    /// Supports arbitrary semitone values.
    Granular,
    /// PSOLA pitch-synchronous. ~2048 sample latency, highest quality.
    /// Supports arbitrary semitone values.
    Psola,
    /// WSOLA waveform-similarity overlap-add. ~1024 sample latency.
    /// Works on any signal (monophonic or polyphonic) without pitch detection.
    Wsola,
    /// Rubber Band Library — professional pitch shifter with formant preservation.
    /// High quality, ~512+ sample latency.
    Rubberband,
    /// Allpass interpolation — Dattorro/Schroeder barberpole style.
    /// ~1024 sample latency (standard), ~256 (live). Classic hardware character.
    Allpass,
    /// Polyphonic Octave Generator — ERB filter bank phase scaling (EHX POG style).
    /// 0 sample latency, polyphonic, octave shifts only (±12, ±24 semitones).
    PolyOctave,
    /// Phase-locked phase vocoder (Laroche–Dolson peak shifting).
    /// Polyphonic, no grain warble, arbitrary ratio. Latency 2048 samples
    /// (42.7 ms @ 48 kHz); `live` = 1024 (21.3 ms).
    Spectral,
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use parameters::{Normalized, ParameterId};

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
        assert_eq!(position(id::ENGINE), Some(2));
        assert_eq!(position("formant"), None);
    }

    #[test]
    fn the_coarse_shift_steps_in_whole_semitones() {
        let semitones = &parameters()[0];
        assert_eq!(semitones.step_count(), Some(49));
        assert_eq!(semitones.plain(Normalized::new(0.5)), 0.0);
        assert_eq!(semitones.plain(Normalized::new(1.0)), 24.0);
        assert_eq!(semitones.plain(Normalized::new(0.0)), -24.0);
    }

    #[test]
    fn the_engine_is_a_choice_of_seven_opening_on_spectral() {
        let engine_parameter = &parameters()[2];
        assert_eq!(engine_parameter.step_count(), Some(7));
        assert_eq!(
            (engine(4.0), engine(5.0), engine(6.0)),
            (Algorithm::PolyOctave, Algorithm::FreqDivider, Algorithm::Pll)
        );
        assert_eq!(engine_parameter.text(engine_parameter.default), "Spectral");
        assert_eq!(engine(engine_parameter.default), Algorithm::Spectral);
        assert_eq!(
            (engine(0.0), engine(1.0), engine(2.0)),
            (Algorithm::Psola, Algorithm::Wsola, Algorithm::Granular)
        );
        assert_eq!(
            (engine(-1.0), engine(9.0)),
            (Algorithm::Psola, Algorithm::Psola),
            "out of range is PSOLA, as the plug-in had it"
        );
    }
}
