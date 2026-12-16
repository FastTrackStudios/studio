// The processor contract's promises, kept by the pitch shifter.
processor_conformance::suite!(|| crate::Pitch::new(time::SampleRate::constant(48_000), 512).1);
