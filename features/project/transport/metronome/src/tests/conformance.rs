//! The processor contract's promises, kept by the metronome.

processor_conformance::suite!(|| crate::metronome(time::SampleRate::constant(48_000)).1);
