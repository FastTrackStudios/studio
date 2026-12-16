//! The processor contract's promises, kept by the click instrument.

processor_conformance::suite!(|| crate::ClickInstrument::new(time::SampleRate::constant(48_000)));
