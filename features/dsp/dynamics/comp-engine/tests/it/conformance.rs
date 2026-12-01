// The processor contract's promises, kept by the compressor.
processor_conformance::suite!(|| comp_engine::Comp::new(time::SampleRate::constant(48_000), 512).1);
