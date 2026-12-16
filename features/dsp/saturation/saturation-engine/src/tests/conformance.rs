// The processor contract's promises, kept by the saturator.
processor_conformance::suite!(|| crate::Saturation::new(time::SampleRate::constant(48_000), 512).1);
