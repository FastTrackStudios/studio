// The processor contract's promises, kept by the reverb.
processor_conformance::suite!(|| reverb_engine::Reverb::new(time::SampleRate::constant(48_000), 512).1);
