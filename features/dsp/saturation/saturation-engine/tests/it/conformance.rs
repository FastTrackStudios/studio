// The processor contract's promises, kept by the saturator.
processor_conformance::suite!(|| saturation_engine::Saturation::new(time::SampleRate::constant(48_000), 512).1);
