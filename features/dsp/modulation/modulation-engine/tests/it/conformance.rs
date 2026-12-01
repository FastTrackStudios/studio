// The processor contract's promises, kept by the modulation effects.
processor_conformance::suite!(|| modulation_engine::Modulation::new(time::SampleRate::constant(48_000), 512).1);
