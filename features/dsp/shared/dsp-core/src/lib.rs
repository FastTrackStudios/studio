//! Shared primitives for the DSP cores.
//!
//! The fx DSP crates each reinvented the same two things, and each reinvention
//! is a place the workspace lint policy has something true to say:
//!
//! - **Numeric conversion.** Every crate had its own scattering of `as`, and
//!   `clippy::as_conversions` is right that a silent conversion in DSP code is
//!   how an index wraps or a length loses precision. [`num`] is the one place
//!   a conversion may happen, with the precondition written down.
//! - **Per-channel state.** Every crate held `[f32; MAX_CHANNELS]` arrays and
//!   clamped the channel index at each entry point, which is both repetitive
//!   and exactly the pattern `clippy::indexing_slicing` cannot verify.
//!   [`channel`] makes an out-of-range channel unconstructible instead, so the
//!   clamp happens once and the accesses are total.
//!
//! `no_std`, and no allocation but where a [`resample`] or a [`rate_match`] is made: these must work on native, in an
//! `AudioWorklet`, and on an embedded target alike.

#![cfg_attr(not(feature = "std"), no_std)]
// Ported as it was: `golden::golden` is the old layout, kept so paths match.
#![allow(clippy::module_inception)]

extern crate alloc;

#[cfg(feature = "audio")]
pub mod audio;
#[cfg(feature = "golden")]
pub mod golden;
#[cfg(feature = "meter")]
pub mod meter;
#[cfg(feature = "modulation")]
pub mod modulation;
pub mod time;

pub mod broken;
pub mod channel;
pub mod convolution;
pub mod glide;
pub mod levels;
pub mod num;
pub mod rate_match;
pub mod resample;

pub use broken::playable;
pub use channel::{Channel, PerChannel};
pub use glide::Glide;
pub use num::{
    count_to_f32, count_to_f64, count_to_i32, f32_to_index, f64_to_index, floor_f64, floor_to_i32, i32_to_f32, i64_to_f64, narrow,
    trunc_to_i32, trunc_to_i64, u32_to_f32, u32_to_index, u64_to_f64,
};

#[cfg(test)]
mod tests;
