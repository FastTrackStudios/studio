//! Following another DAW's clock: the decoders, from `ignition-daw`.
//!
//! [`timecode`] decodes MTC quarter frames, LTC audio and Art-Net timecode;
//! [`beat_clock`] decodes MIDI beat clock and Song Position Pointer. The
//! decoders are pure and always built; reading them from a MIDI port
//! (features `mtc`, `midi-clock`) or an audio input (feature `ltc`) is
//! behind a feature, as it was.

// Ported as is; lints are addressed in the later full pass.
#![allow(clippy::all, clippy::pedantic)]

pub mod beat_clock;
pub mod timecode;
pub mod transport;

pub use beat_clock::{BeatSource, MidiClockDecoder};
pub use transport::TransportSource;
