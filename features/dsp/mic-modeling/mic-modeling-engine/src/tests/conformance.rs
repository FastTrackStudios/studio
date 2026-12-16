// The processor contract's promises, kept by the mic modeller.
use super::common;

processor_conformance::suite!(|| crate::Mic::new(time::SampleRate::constant(48_000), common::models()).expect("the default mic").1);
