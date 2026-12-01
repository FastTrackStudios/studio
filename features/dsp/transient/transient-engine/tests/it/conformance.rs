// The processor contract's promises, kept by the transient designer.
processor_conformance::suite!(|| transient_engine::Transient::new(time::SampleRate::constant(48_000)).1);
