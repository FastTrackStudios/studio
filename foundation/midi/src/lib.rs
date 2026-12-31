//! MIDI as a media kind: short messages, each on a frame inside the block.
//!
//! Several outputs into one input are merged in time order; messages on the
//! same frame keep the order of the connections (the one connected first
//! comes first). A delay moves each message later by its length, into a
//! later block if it has to, so it stays sample-accurate.
#![no_std]
#![forbid(unsafe_code)]

mod turn;

pub use turn::Turn;

use processor::{Event, EventDelay, Events, Format, Media};

/// The MIDI kind, for `Port::input::<Midi>(..)`.
pub struct Midi;

/// One message of up to three bytes, on a frame of the block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MidiEvent {
    pub offset: u32,
    pub bytes: [u8; 3],
    /// A written note's turn among an instrument's alternate recordings, on
    /// its note-on: the same wherever playing starts. `None`: played live,
    /// it takes whatever comes next.
    pub turn: Option<Turn>,
}

impl MidiEvent {
    pub const fn note_on(offset: u32, channel: u8, note: u8, velocity: u8) -> MidiEvent {
        MidiEvent {
            offset,
            bytes: [0x90 | (channel & 0x0f), note & 0x7f, velocity & 0x7f],
            turn: None,
        }
    }

    pub const fn note_off(offset: u32, channel: u8, note: u8) -> MidiEvent {
        MidiEvent {
            offset,
            bytes: [0x80 | (channel & 0x0f), note & 0x7f, 0],
            turn: None,
        }
    }

    /// The note and its velocity, if this starts one. A note-on with
    /// velocity 0 is a note-off, as the MIDI standard says.
    pub const fn started_note(&self) -> Option<(u8, u8)> {
        match self.bytes {
            [status, note, velocity] if status & 0xf0 == 0x90 && velocity > 0 => Some((note, velocity)),
            _ => None,
        }
    }
}

impl Event for MidiEvent {
    fn offset(&self) -> u32 {
        self.offset
    }
    fn at(self, offset: u32) -> MidiEvent {
        MidiEvent { offset, ..self }
    }
}

impl Media for Midi {
    const NAME: &'static str = "midi";
    const FAN_IN: bool = true;
    type Buffer = Events<MidiEvent>;
    type Delay = EventDelay<MidiEvent>;

    fn buffer(format: &Format) -> Events<MidiEvent> {
        Events::with_capacity(format.events as usize)
    }
    fn clear(buffer: &mut Events<MidiEvent>, _: u32) {
        buffer.clear();
    }
    fn merge(into: &mut Events<MidiEvent>, from: &Events<MidiEvent>, _: u32) {
        into.merge(from);
    }
    fn delay_line(frames: u32, format: &Format) -> EventDelay<MidiEvent> {
        EventDelay::new(frames, format.events as usize)
    }
    fn delay(line: &mut EventDelay<MidiEvent>, buffer: &mut Events<MidiEvent>, frames: u32) {
        line.apply(buffer, frames);
    }

    const PARTS: bool = true;
    fn part(into: &mut Events<MidiEvent>, from: &Events<MidiEvent>, at: u32, frames: u32) {
        into.take_part(from, at, frames);
    }
    fn join(into: &mut Events<MidiEvent>, from: &Events<MidiEvent>, at: u32, _: u32) {
        into.put_part(from, at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_on_with_velocity_starts_a_note_and_nothing_else_does() {
        assert_eq!(MidiEvent::note_on(0, 0, 60, 100).started_note(), Some((60, 100)));
        assert_eq!(MidiEvent::note_on(0, 0, 60, 0).started_note(), None, "velocity 0 is a note-off");
        assert_eq!(MidiEvent::note_off(0, 0, 60).started_note(), None);
    }

    #[test]
    fn two_sources_merge_in_time_order_and_the_first_connected_wins_a_tie() {
        let format = Format {
            max_frames: 64,
            channels: 0,
            events: 8,
        };
        let (mut first, mut second) = (Midi::buffer(&format), Midi::buffer(&format));
        first.push(MidiEvent::note_on(10, 0, 60, 100));
        second.push(MidiEvent::note_on(10, 0, 62, 100));
        second.push(MidiEvent::note_on(4, 0, 64, 100));
        let mut input = Midi::buffer(&format);
        Midi::merge(&mut input, &first, 64);
        Midi::merge(&mut input, &second, 64);
        let notes: [u8; 3] = core::array::from_fn(|n| input.as_slice()[n].bytes[1]);
        assert_eq!(notes, [64, 60, 62]);
    }
}
