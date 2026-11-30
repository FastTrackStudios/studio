//! The two pieces of the sampler's `native` synth module the voice engine
//! uses (the rest is the synth, which stays with the synth rig).

pub mod adsr;
pub mod breakpoints;

pub use adsr::{Adsr, AdsrParams};
pub use breakpoints::{set_tempo_bpm, tempo_bpm};
