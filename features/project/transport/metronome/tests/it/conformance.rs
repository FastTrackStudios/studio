//! The processor contract's promises, kept by the metronome.

processor_conformance::suite!(|| metronome::Metronome::new(time::SampleRate::constant(48_000)));
