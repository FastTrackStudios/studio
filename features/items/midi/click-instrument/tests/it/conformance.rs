//! The processor contract's promises, kept by the click instrument.

processor_conformance::suite!(|| click_instrument::ClickInstrument::new(time::SampleRate::constant(48_000)));
