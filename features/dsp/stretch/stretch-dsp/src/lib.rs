//! Stereo phase-locked phase vocoder: time-stretch and pitch-shift, from
//! `stretch-pv`.
//!
//! The old crate also exported itself through `stretch-abi`'s C vtable for
//! dynamic loading; that ABI goes away (open decision 3), so only the
//! algorithm modules were moved.

// Ported as is; lints are addressed in the later full pass.
#![allow(clippy::all, clippy::pedantic)]

pub mod map;
pub mod num;
pub mod pv;

#[cfg(test)]
mod tests;
