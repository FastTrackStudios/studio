//! A track's MIDI input node keeps every processor's promises.

use midi_ports::live::{Heard, Route, midi_in};

processor_conformance::suite!(|| midi_in().1.tap(Route { slot: None, channel: None }, Heard::Always).expect("a tap").1);

mod clock_out {
    use midi_ports::lead::{Leading, clock_out};

    processor_conformance::suite!(|| clock_out(rtrb::RingBuffer::new(64).0, Leading::NOWHERE).0);
}
