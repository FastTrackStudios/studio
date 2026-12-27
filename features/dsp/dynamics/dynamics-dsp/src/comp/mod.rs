//! Model-specific compressor controls and reusable DSP components.
//!
//! [`CompressorConfig`] prepares a [`Model`] (`Generic`, `La2aGray`, or `ProC`)
//! for bounded stereo processing. [`components`] exposes replaceable detector,
//! gain-law, envelope, and coloration stages. [`styles`] supplies data-driven
//! parameters for all 12 Pro-C 3 styles on those shared components. [`la2a`]
//! composes the measured Gray gain law and [`opto::OptoCell`].
//!
//! ```
//! use dynamics_dsp::comp::{CompressorConfig, La2aControls, Model, ProcessSpec};
//! # fn main() -> Result<(), dynamics_dsp::comp::Error> {
//! let prepared = CompressorConfig::new(Model::La2aGray(La2aControls {
//!     peak_reduction: 0.67, gain: 0.286,
//! })).prepare(ProcessSpec::new(48_000.0, 512)?)?;
//! let mut processor = prepared.processor();
//! processor.process_stereo(&mut [0.0; 512], &mut [0.0; 512])?;
//! # Ok(())
//! # }
//! ```

// Realtime guard. This crate runs on an audio callback, so the calls in
// clippy.toml's disallowed-methods list (locks, env, sleep) are real bugs here
// even though they are allowed workspace-wide off the audio thread.
#![deny(clippy::disallowed_methods)]

/// Number of stereo channels processed by the compressor.
pub const CHANNELS: usize = 2;

pub mod biquad;
pub mod chain;
pub mod components;
pub mod la2a;
pub mod model;
pub mod multiband;
pub mod opto;
pub mod oversample;
pub mod profiles;
pub mod styles;

pub use biquad::{design_highpass_biquad, design_lowpass_biquad};
pub use chain::CompChain;
pub use components::{
    AdaptiveEnvelope, AttackRelease, CharacterMode, CharacterStage, Coloration, Compressor, DynamicsCurve, DynamicsMode, Envelope,
    GainComputer, HardKnee, LevelDetector, PeakDetector, PeakRmsDetector, Transparent,
};
pub use model::{
    CleanLane, CompressorConfig, CompressorProcessor, Error, GenericControls, Glide, La2aControls, MeterSnapshot, Model, Pan, Parallel,
    PreparedCompressor, ProCControls, ProcessSpec, SidechainBand, SidechainSource, StereoLinkMode, balance, biquad_magnitude_db,
};
pub use multiband::{CompressionBand, MultiBandCompressor};
pub use oversample::{OversampleFactor, StereoOversampler};
pub use styles::{STYLE_SPECS, StyleCurveBehavior, StyleSpec, style_spec};
