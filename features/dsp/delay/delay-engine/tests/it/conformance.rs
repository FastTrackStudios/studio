// The processor contract's promises, kept by the delay.
processor_conformance::suite!(|| delay_engine::Delay::new(time::SampleRate::constant(48_000), 512).1);
