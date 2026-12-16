//! The processor contract's promises.

processor_conformance::suite!(|| crate::Sampler::new(processor_conformance::FORMAT.max_frames).1);
