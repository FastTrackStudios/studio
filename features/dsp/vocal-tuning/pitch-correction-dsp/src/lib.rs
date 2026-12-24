//! Live pitch correction's sound: samples in, the same voice on the note out.
//!
//! [`Detector`] finds the voice's period as the samples come in (coarsely at
//! 12 kHz, then exactly in the samples themselves); [`Retune`] says which
//! note is meant and how much of the way there the voice is; [`Corrector`]
//! plays it, a period at a time. Everything is allocated when it's made.
//!
//! The note editor's engine (`vocal-tuning-dsp`) hears a whole recording
//! before it plays any of it. This can't look ahead further than its delay.
#![forbid(unsafe_code)]

mod corrector;
mod detector;
mod retune;

pub use self::corrector::{Corrector, LOWEST, Settings};
pub use self::detector::{Detector, Look};
pub use self::retune::{Aim, Bent, Retune};

#[cfg(test)]
mod tests;
