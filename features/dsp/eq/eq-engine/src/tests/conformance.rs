// The processor contract's promises, kept by the EQ.
processor_conformance::suite!(|| crate::Eq::new(time::SampleRate::constant(48_000), 512).1);
