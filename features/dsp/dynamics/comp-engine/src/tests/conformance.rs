// The processor contract's promises, kept by the compressor.
processor_conformance::suite!(|| crate::Comp::new(time::SampleRate::constant(48_000), 512).1);
