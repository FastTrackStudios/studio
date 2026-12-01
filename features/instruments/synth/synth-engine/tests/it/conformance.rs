//! The processor contract's promises.

processor_conformance::suite!(|| synth_engine::Synth::new(processor_conformance::FORMAT.max_frames, 48_000.0).1);
