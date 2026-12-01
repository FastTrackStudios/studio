//! A track's MIDI input node keeps every processor's promises.

use midi_ports::live::{Heard, Route, midi_in};

processor_conformance::suite!(|| midi_in().1.tap(Route { slot: None, channel: None }, Heard::Always).expect("a tap").1);
