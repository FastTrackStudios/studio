// The processor contract's promises, kept by the unison.
processor_conformance::suite!(|| unison_engine::Unison::new(time::SampleRate::constant(48_000), 512).1);
