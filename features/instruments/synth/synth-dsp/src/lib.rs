//! The synth's algorithms: the [`Soundsource`](soundsource::Soundsource)
//! generator trait and its adapter to a plug-in leaf, the polyphonic
//! subtractive oscillator ([`NativeOscillator`](native_osc::NativeOscillator)),
//! the wavetable source and the native DSP inside a voice. Moved from today's
//! sampler (`soundsource.rs`, `native_osc.rs`, `native/`) as they were.
//! `synth-engine` runs a generator as a processor.

// Moved as it was. The old workspace denied clippy pedantic and nursery, so
// its `#[expect]`s for those lints have nothing to meet here.
#![allow(unfulfilled_lint_expectations)]

pub mod audio_soundsource;
pub mod native;
pub mod native_osc;
pub mod soundsource;

pub use crate::audio_soundsource::AudioSoundsource;
pub use crate::native_osc::{BlockParams, NativeOscillator, WaveShape};
pub use crate::soundsource::{Soundsource, SoundsourceLeaf};

/// The old midi crate's types these modules name, as plugin-instance carries
/// them (the old midi crate is not moved).
pub(crate) mod midi {
    pub(crate) use plugin_instance::daw_proto::midi::NoteExpressionDim;
    pub(crate) use plugin_instance::midi_event::MidiEvent;
    pub(crate) use plugin_instance::midi_number::*;
}
