//! The processor contract's promises, kept by the reverb.

processor_conformance::suite!(|| reverb_engine::Reverb::new(reverb::AlgorithmType::Plate, time::SampleRate::constant(48_000), 512).1);
