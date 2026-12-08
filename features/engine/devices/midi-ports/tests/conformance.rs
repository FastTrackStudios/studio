//! A track's MIDI input node keeps every processor's promises.

use midi_ports::live::{Heard, Route, midi_in};

processor_conformance::suite!(|| midi_in()
    .1
    .tap(Route { slot: None, channel: None }, Heard::Always)
    .expect("a tap")
    .1);

mod track_out {
    use midi_ports::track_out::{Sending, track_out};

    processor_conformance::suite!(|| track_out(
        rtrb::RingBuffer::new(64).0,
        Sending {
            slot: Some(0),
            channel: None
        }
    )
    .0);
}

mod clock_out {
    use midi_ports::lead::{Leading, clock_out};

    processor_conformance::suite!(|| clock_out(rtrb::RingBuffer::new(64).0, Leading::NOWHERE).0);
}
