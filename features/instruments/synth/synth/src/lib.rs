//! The synth's parameters, as `parameters` describes any processor's: what
//! a slot holding `fts:synth` numbers, what a face draws and what
//! automation moves. And the table they're made from: the waves its
//! oscillator plays ([`Wave`]), moved here from `synth-dsp` so that a face
//! needs no DSP.
//!
//! These are `synth-dsp`'s native oscillator's (`NativeOscillator`, the
//! generator `fts:synth` plays): its parameter numbers, ids, ranges and
//! defaults, moved from `native_osc.rs` (its `P_*` numbers, `MAX_*` ranges
//! and `SynthParams::default`), which now names them from here. That
//! oscillator takes each one normalized and maps it linearly onto these
//! ranges (the cutoff on its filter's 20 Hz to 20 kHz exponential scale, a
//! logarithmic taper here), so a value's position here is the position it
//! is handed. The wave was a construction choice; it is the last parameter,
//! so the others keep their numbers. The wavetable generator has its own
//! parameters, not these.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;

use alloc::vec::Vec;

use parameters::{Parameter, Taper, Unit};

/// The waves the oscillator plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wave {
    #[default]
    Sine,
    Saw,
    Square,
    Triangle,
}

impl Wave {
    /// Every wave, in the order the [`id::WAVE`] parameter numbers them.
    pub const ALL: [Wave; 4] = [Wave::Sine, Wave::Saw, Wave::Square, Wave::Triangle];

    /// Its name, as a face shows it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Wave::Sine => "Sine",
            Wave::Saw => "Saw",
            Wave::Square => "Square",
            Wave::Triangle => "Triangle",
        }
    }

    /// The wave at `index` of [`ALL`](Self::ALL), the nearest end for one out of range.
    #[must_use]
    pub fn at(index: usize) -> Wave {
        Wave::ALL[index.min(Wave::ALL.len() - 1)]
    }
}

/// The longest envelope segment, seconds (`native_osc.rs`'s `MAX_SEG_S`).
pub const MAX_SEGMENT_S: f64 = 8.0;
/// The widest pitch-bend range, semitones (`MAX_BEND_ST`).
pub const MAX_BEND_ST: f64 = 24.0;
/// The fastest vibrato, Hz (`MAX_VIB_HZ`); the oscillator plays no slower than [`MIN_VIBRATO_HZ`].
pub const MAX_VIBRATO_HZ: f64 = 12.0;
pub const MIN_VIBRATO_HZ: f64 = 0.1;
/// The deepest vibrato at full mod wheel, semitones (`MAX_VIB_ST`).
pub const MAX_VIBRATO_ST: f64 = 1.0;
/// The cutoff's range, Hz: the native filter's exponential scale.
pub const MIN_CUTOFF_HZ: f64 = 20.0;
pub const MAX_CUTOFF_HZ: f64 = 20_000.0;

/// The parameters' ids, as the oscillator names them (persisted: never change).
pub mod id {
    pub const AMP_ATTACK: &str = "amp_attack";
    pub const AMP_DECAY: &str = "amp_decay";
    pub const AMP_SUSTAIN: &str = "amp_sustain";
    pub const AMP_RELEASE: &str = "amp_release";
    pub const FILTER_ATTACK: &str = "filter_attack";
    pub const FILTER_DECAY: &str = "filter_decay";
    pub const FILTER_SUSTAIN: &str = "filter_sustain";
    pub const FILTER_RELEASE: &str = "filter_release";
    pub const CUTOFF: &str = "cutoff";
    pub const RESONANCE: &str = "resonance";
    pub const ENVELOPE_AMOUNT: &str = "env_amt";
    pub const BEND_RANGE: &str = "bend_range";
    pub const VIBRATO_RATE: &str = "vib_rate";
    pub const VIBRATO_DEPTH: &str = "vib_depth";
    pub const WAVE: &str = "wave";
}

/// Each parameter's number: its place in [`parameters`], the number the
/// oscillator's `set_param` takes (`native_osc.rs`'s `P_*`).
pub mod number {
    pub const AMP_ATTACK: u32 = 0;
    pub const AMP_DECAY: u32 = 1;
    pub const AMP_SUSTAIN: u32 = 2;
    pub const AMP_RELEASE: u32 = 3;
    pub const FILTER_ATTACK: u32 = 4;
    pub const FILTER_DECAY: u32 = 5;
    pub const FILTER_SUSTAIN: u32 = 6;
    pub const FILTER_RELEASE: u32 = 7;
    pub const CUTOFF: u32 = 8;
    pub const RESONANCE: u32 = 9;
    pub const ENVELOPE_AMOUNT: u32 = 10;
    pub const BEND_RANGE: u32 = 11;
    pub const VIBRATO_RATE: u32 = 12;
    pub const VIBRATO_DEPTH: u32 = 13;
    pub const WAVE: u32 = 14;
}

/// The defaults, plain (`SynthParams::default`, its amp envelope
/// `sampler-dsp`'s `AdsrParams::default`).
pub mod default {
    pub const AMP_ATTACK_S: f64 = 0.003;
    pub const AMP_DECAY_S: f64 = 0.25;
    pub const AMP_SUSTAIN: f64 = 0.8;
    pub const AMP_RELEASE_S: f64 = 0.15;
    pub const FILTER_ATTACK_S: f64 = 0.005;
    pub const FILTER_DECAY_S: f64 = 0.3;
    pub const FILTER_SUSTAIN: f64 = 0.7;
    pub const FILTER_RELEASE_S: f64 = 0.2;
    /// Wide open.
    pub const CUTOFF_HZ: f64 = super::MAX_CUTOFF_HZ;
    pub const RESONANCE: f64 = 0.0;
    pub const ENVELOPE_AMOUNT: f64 = 0.0;
    pub const BEND_RANGE_ST: f64 = 2.0;
    pub const VIBRATO_RATE_HZ: f64 = 5.0;
    pub const VIBRATO_DEPTH_ST: f64 = 0.5;
}

/// How many parameters the synth has ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = 15;

/// Where parameter `id` is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == parameters::ParameterId::name(id))
}

fn seconds(id: &str, name: &str, default: f64) -> Parameter {
    Parameter::new(id, name, Unit::Seconds, 0.0, MAX_SEGMENT_S, default)
}

/// The synth's parameters, in the oscillator's order: a parameter's place
/// here is its number on an effect slot and in the oscillator.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    let waves: Vec<&str> = Wave::ALL.iter().map(|w| w.name()).collect();
    alloc::vec![
        seconds(id::AMP_ATTACK, "Amp Attack", default::AMP_ATTACK_S),
        seconds(id::AMP_DECAY, "Amp Decay", default::AMP_DECAY_S),
        Parameter::new(id::AMP_SUSTAIN, "Amp Sustain", Unit::Percent, 0.0, 1.0, default::AMP_SUSTAIN),
        seconds(id::AMP_RELEASE, "Amp Release", default::AMP_RELEASE_S),
        seconds(id::FILTER_ATTACK, "Filter Attack", default::FILTER_ATTACK_S),
        seconds(id::FILTER_DECAY, "Filter Decay", default::FILTER_DECAY_S),
        Parameter::new(
            id::FILTER_SUSTAIN,
            "Filter Sustain",
            Unit::Percent,
            0.0,
            1.0,
            default::FILTER_SUSTAIN
        ),
        seconds(id::FILTER_RELEASE, "Filter Release", default::FILTER_RELEASE_S),
        Parameter::new(id::CUTOFF, "Cutoff", Unit::Hertz, MIN_CUTOFF_HZ, MAX_CUTOFF_HZ, default::CUTOFF_HZ).with_taper(Taper::Logarithmic),
        Parameter::new(id::RESONANCE, "Resonance", Unit::Percent, 0.0, 1.0, default::RESONANCE),
        Parameter::new(
            id::ENVELOPE_AMOUNT,
            "Filter Env Amount",
            Unit::Number { decimals: 2 },
            -1.0,
            1.0,
            default::ENVELOPE_AMOUNT
        ),
        Parameter::new(
            id::BEND_RANGE,
            "Bend Range",
            Unit::Semitones,
            0.0,
            MAX_BEND_ST,
            default::BEND_RANGE_ST
        ),
        Parameter::new(
            id::VIBRATO_RATE,
            "Vibrato Rate",
            Unit::Hertz,
            0.0,
            MAX_VIBRATO_HZ,
            default::VIBRATO_RATE_HZ
        ),
        Parameter::new(
            id::VIBRATO_DEPTH,
            "Vibrato Depth",
            Unit::Semitones,
            0.0,
            MAX_VIBRATO_ST,
            default::VIBRATO_DEPTH_ST
        ),
        Parameter::choice(id::WAVE, "Wave", &waves),
    ]
}

#[cfg(test)]
mod tests;
