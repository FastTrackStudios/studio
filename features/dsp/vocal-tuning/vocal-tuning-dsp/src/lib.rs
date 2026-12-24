//! Vocal tuning's ears and voice.
//!
//! - [`Heard::listen`] hears a take: where it's voiced, a mark on every
//!   period of the voice, and the pitch between them. Off the audio thread,
//!   once per recording.
//! - [`Heard::notes`] cuts what it heard into notes.
//! - [`Plan::new`] works out, for a take's [`vocal_tuning::Tuning`], what
//!   plays when: stretches of the recording as it is, and single periods of
//!   it laid out at a new pace. Off the audio thread, once per edit.
//! - [`Plan::render`] plays any part of a plan. It reads, adds and nothing
//!   else: no memory of the last block, no allocation, the same samples
//!   wherever it starts. What isn't edited is the recording, bit for bit.
//!
//! The method is pitch-synchronous overlap-add (Moulines & Charpentier,
//! 1990): a period either side of each mark is one grain; grains closer
//! together sound higher, and each keeps its own shape, so the formants stay
//! where they were. Moving the formants is reading a grain faster or slower.

mod listen;
mod marks;
pub mod measure;
mod notes;
mod plan;
mod render;
pub mod sinc;

pub use self::listen::{CURVE_HOP, Heard, Mark, Run};
pub use self::notes::{Shape, shape};
pub use self::plan::{Plan, asked_curve};
pub use self::render::read_from;
pub use pitch_detection_dsp::swift_f0::F0Frame;

/// MIDI note number of `hz`.
pub fn to_midi(hz: f64) -> f64 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

/// The frequency of MIDI note number `midi`, in Hz.
pub fn to_hz(midi: f64) -> f64 {
    440.0 * 2f64.powf((midi - 69.0) / 12.0)
}

#[cfg(test)]
mod tests;
