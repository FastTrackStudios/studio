//! Multiband Saturn-class saturation engine (`MultibandConfig` →
//! `PreparedMultiband` → `MultibandProcessor`).
//!
//! Architecture matches `eq-dsp`:
//! - Build a typed [`MultibandConfig`],
//! - Validate and design filters/FFT kernels off the audio thread via
//!   [`MultibandConfig::prepare`] → [`PreparedMultiband`],
//! - Run on the audio thread with [`MultibandProcessor::new`],
//!   [`MultibandProcessor::apply`], and [`MultibandProcessor::process_stereo`]
//!   with zero heap allocations, zero locks, and exact sample latency.

mod color;
pub mod config;
pub mod crossover;
pub mod modulation;
pub mod monitor;
pub mod oversampler;
mod parameters;
pub mod prepared;
pub mod shaper;
mod tape;

pub use config::{BandConfig, MultibandConfig, MultibandError, ProcessSpec};
pub use crossover::{CrossoverDesign, CrossoverProcessor, LINEAR_PHASE_LATENCY, crossover_latency, sanitize_cutoffs};
pub use modulation::{MidiModEvent, ModOffsets, ModReadings, ModSlotConfig, ModSourceConfig, ModulationEngine, SourceOptions};
pub use oversampler::{MAX_OVERSAMPLER_LATENCY, MonoOversampler, StereoOversampler, oversampler_latency};
pub use prepared::{MultibandMeters, MultibandProcessor, PreparedMultiband};
pub use shaper::{BandMeter, BandRuntimeParams, BandShaper, evaluate_style_transfer};
