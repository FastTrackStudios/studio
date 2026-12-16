// The processor contract's promises, kept by the transient designer.
processor_conformance::suite!(|| crate::Transient::new(time::SampleRate::constant(48_000)).1);
