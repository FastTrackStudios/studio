//! Delay DSP engine — time-based effects for the plugin suite.
//!
//! Based on techniques from qdelay (tiagolr) and `ChowDSP`'s `AnalogTapeModel`.
//!
//! - [`tape_delay::TapeDelay`] — Tape echo with wow/flutter, feedback filtering,
//!   saturation, ducking, and diffusion
//! - [`pitch_delay::PitchDelay`] — Per-repeat pitch shifting with granular crossfade
//! - [`engine::DelayEngine`] — Unified wrapper over all delay styles
//! - [`chain::DelayChain`] — Full stereo delay with ping-pong, swing, and mix
// Ported as it was: the old workspace denied pedantic (its #[expect]s go unmet here); let-else on an array is style; multitap's 1.618 is a spacing ratio as written, and the constant would change its value.
#![allow(unfulfilled_lint_expectations, irrefutable_let_patterns, clippy::approx_constant)]
// Realtime guard. This crate runs on an audio callback, so the calls in
// clippy.toml's disallowed-methods list (locks, env, sleep) are real bugs here
// even though they are allowed workspace-wide off the audio thread.
#![deny(clippy::disallowed_methods)]


pub mod bbd_core;
pub mod bbd_delay;
pub mod chain;
pub mod clean_delay;
pub mod drum_delay;
pub mod engine;
pub mod filter_delay;
pub mod lofi_delay;
pub mod loop_filter;
pub mod loop_fx;
pub mod modulation;
pub mod multitap_delay;
pub mod oilcan_delay;
pub mod pattern;
pub mod pitch_delay;
pub mod reverb_delay;
pub mod reverse_delay;
pub mod rhythm_delay;
pub mod shimmer_delay;
pub mod spectral_delay;
pub mod tape_delay;
pub mod smear;
pub mod taps;
pub mod tilt;

pub use self::engine::DelayEngine;

pub use self::modulation::WobbleShape;
pub use bbd_delay::BbdVoice;
pub use chain::{DelayChain, HeadMode, TapDivision};
pub use drum_delay::{DrumHead, DrumSpacing, GOLDEN_HEADS, HeadPlayback, SILVER_HEADS};
pub use filter_delay::{FilterLfoShape, FilterLocation};
pub use lofi_delay::LoFiFilterShape;
pub use multitap_delay::{FeedbackMode, MAX_TAPS, Tap, TapFilter, TapGrid, TapPreset};
pub use oilcan_delay::OilCanHeads;
pub use pitch_delay::{IceInterval, IceSlice};
pub use spectral_delay::{DensityMode, GrainDirection, GrainShape};
pub use tape_delay::{SaturationType, TapeSpeed, TapeVoice};

/// Equal-power pan gains — see [`dsp_core::audio::stereo::pan_equal_power`]
/// (centered = unity both sides; hard pans full-power one side).
#[inline]
pub(crate) fn pan_gains(pan: f64) -> (f64, f64) {
    dsp_core::audio::stereo::pan_equal_power(pan)
}

#[cfg(test)]
mod tests;
