//! The amp, cab and pedal models, as processors apart from any chain that
//! composes them: a NAM capture (amp or drive) with its loudness
//! calibration, a cabinet impulse response convolved, and two amps in
//! parallel. Moved from today's sampler (`nam.rs`, `nam_calibrate.rs`,
//! `loudness.rs`, `convolver.rs`, `amp_blend.rs`, `assets.rs`) as they were.
//! Each model is a [`plugin_instance::PluginInstance`], as the sampler's FX
//! chains and the signal chain's blocks run them.
//!
//! Amps are captures only (there is no circuit model); the captures and IRs
//! themselves are data (the private `rig-models` repository).

// Moved as it was. The old workspace denied clippy pedantic and nursery, so
// its `#[expect]`s for those lints have nothing to meet here.
#![allow(unfulfilled_lint_expectations)]

pub mod amp_blend;
pub mod assets;
pub mod cab;
pub mod convolver;
pub mod loudness;
pub mod nam;
#[cfg(not(target_arch = "wasm32"))]
pub mod nam_calibrate;

pub use crate::convolver::Convolver;
pub use crate::nam::NamProcessor;
