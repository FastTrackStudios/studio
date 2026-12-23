//! Reverb DSP engine — comprehensive reverb processor with 12 algorithm types.
//!
//! # Architecture
//!
//! Signal flow: Input → Input HP/LP → Pre-Delay → Algorithm → Output EQ → Width → Mix
//!
//! # Algorithms
//!
//! **Phase 1 — Classic:**
//! - [`algorithms::room`] — FDN + early reflections
//! - [`algorithms::hall`] — Large FDN with modulated allpass diffusion
//! - [`algorithms::plate`] — Dattorro tank topology (1997 paper)
//! - [`algorithms::spring`] — Waveguide + allpass dispersion
//!
//! **Phase 2 — Extended:**
//! - [`algorithms::cloud`] — CloudSeed-style ambient (multitap → diffuser → parallel delays)
//! - [`algorithms::bloom`] — Multi-diffusion feeding FDN tank
//! - [`algorithms::shimmer`] — Pitch-shifted feedback reverb
//! - [`algorithms::chorale`] — Formant-filtered pitch-shifted reverb
//! - [`algorithms::magneto`] — Multi-head tape delay + progressive diffusion
//! - [`algorithms::nonlinear`] — Shaped envelopes (reverse, gate, swoosh, ramp)
//! - [`algorithms::swell`] — Envelope-controlled reverb buildup
//! - [`algorithms::reflections`] — Geometric early reflections
// calibration_tables.rs is measured data: a value near PI or 1/PI is a measurement, not the constant.
#![allow(clippy::approx_constant)]
// Ported as it was: lints this toolchain or workspace adds that the old one didn't (the old workspace denied pedantic, so its #[expect]s go unmet; as_chunks and let-else are style).
#![allow(unfulfilled_lint_expectations, clippy::chunks_exact_to_as_chunks, irrefutable_let_patterns)]
// Realtime guard. This crate runs on an audio callback, so the calls in
// clippy.toml's disallowed-methods list (locks, env, sleep) are real bugs here
// even though they are allowed workspace-wide off the audio thread.
#![deny(clippy::disallowed_methods)]

pub mod algorithm;
pub mod algorithms;
pub mod analysis;
pub mod calibration;
pub mod chain;
pub mod gate;
pub mod ir;
pub mod post_eq;
pub mod primitives;
pub mod spectra;
pub mod tail;

pub use algorithm::{
    AlgorithmParams, BloomParams, ChamberColor, ChamberParams, ChoirVoice, ChoraleParams, ChoraleResonance, ChoraleVowel,
    CloudParams, ConvolutionModParams, HallParams, ImpulseDirection, ImpulseParams, ImpulseTail, IrSlot, MagnetoHeads, MagnetoParams,
    MagnetoSpacing, NlShape, NonLinearParams, ReverbAlgorithm, ReverbVoice, ShimmerFeedbackMode, ShimmerParams, SpringDwell, SpringParams,
    SwellType,
};
pub use chain::{InfiniteMode, ReverbChain};
pub use spectra::{Spectra, SpectraFrame};
pub use tail::Tail;

#[cfg(test)]
mod tests;
