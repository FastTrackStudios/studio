// The processor contract's promises, kept by the limiter.
processor_conformance::suite!(|| crate::Limiter::new(time::SampleRate::constant(48_000), 512).1);
