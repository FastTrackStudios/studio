//! The processor contract's promises, kept by the metronome.

processor_conformance::suite!(|| metronome::metronome(time::SampleRate::constant(48_000)).1);
