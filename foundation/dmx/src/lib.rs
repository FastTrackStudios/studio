//! DMX as a media kind: a channel of a universe set to a level, on a frame
//! inside the block, so a cue lands on the same frame as the downbeat it's
//! written on.
//!
//! Several outputs into one input are merged in time order, and on one frame
//! in the order of the connections. Applying them in that order to a
//! [`Universe`] makes the **latest take precedence** (LTP), and on a tie the
//! source connected last wins. That's the rule for raw DMX. Lighting's
//! richer rules (highest-takes-precedence for dimmers, playback priorities)
//! are decided before DMX is made, by whatever plays the show, as the old
//! engine does in attribute space.
#![no_std]
#![forbid(unsafe_code)]

use processor::{Event, EventDelay, Events, Format, Media};

/// The DMX kind, for `Port::output::<Dmx>(..)`.
pub struct Dmx;

/// Channels in a universe.
pub const CHANNELS: usize = 512;

/// The most universes one DMX port carries a whole frame of: what a show
/// engine drives and the lighting outlet holds.
pub const UNIVERSES: usize = 8;

/// The fewest events a DMX port holds in one block, whatever the graph's
/// [`Format::events`]: every channel of every universe twice (a jump's whole
/// frame and the frame after it can start in one block), so a cue that
/// changes the whole rig lands in the frame of its downbeat. Allocated with
/// the graph, before the real-time thread starts.
pub const EVENTS_PER_BLOCK: usize = 2 * UNIVERSES * CHANNELS;

/// How many events a DMX buffer of `format` holds.
fn capacity(format: &Format) -> usize {
    (format.events as usize).max(EVENTS_PER_BLOCK)
}

/// One channel set to one level, on a frame of the block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DmxEvent {
    pub offset: u32,
    pub universe: u16,
    /// From 0 to 511.
    pub channel: u16,
    pub level: u8,
}

impl Event for DmxEvent {
    fn offset(&self) -> u32 {
        self.offset
    }
    fn at(self, offset: u32) -> DmxEvent {
        DmxEvent { offset, ..self }
    }
}

/// Every channel of one universe, as an output (or a fixture) holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Universe {
    pub number: u16,
    pub levels: [u8; CHANNELS],
}

impl Universe {
    pub const fn new(number: u16) -> Universe {
        Universe {
            number,
            levels: [0; CHANNELS],
        }
    }

    /// Apply a block's events in order: the last one on a channel stays.
    pub fn apply(&mut self, events: &Events<DmxEvent>) {
        for event in events.iter().filter(|event| event.universe == self.number) {
            if let Some(level) = self.levels.get_mut(usize::from(event.channel)) {
                *level = event.level;
            }
        }
    }
}

impl Media for Dmx {
    const NAME: &'static str = "dmx";
    const FAN_IN: bool = true;
    type Buffer = Events<DmxEvent>;
    type Delay = EventDelay<DmxEvent>;

    fn buffer(format: &Format) -> Events<DmxEvent> {
        Events::with_capacity(capacity(format))
    }
    fn clear(buffer: &mut Events<DmxEvent>, _: u32) {
        buffer.clear();
    }
    fn merge(into: &mut Events<DmxEvent>, from: &Events<DmxEvent>, _: u32) {
        into.merge(from);
    }
    fn delay_line(frames: u32, format: &Format) -> EventDelay<DmxEvent> {
        EventDelay::new(frames, capacity(format))
    }
    fn delay(line: &mut EventDelay<DmxEvent>, buffer: &mut Events<DmxEvent>, frames: u32) {
        line.apply(buffer, frames);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMAT: Format = Format {
        max_frames: 64,
        channels: 0,
        events: 8,
    };

    impl DmxEvent {
        fn with_universe(self, universe: u16) -> DmxEvent {
            DmxEvent { universe, ..self }
        }
    }

    fn set(offset: u32, channel: u16, level: u8) -> DmxEvent {
        DmxEvent {
            offset,
            universe: 1,
            channel,
            level,
        }
    }

    #[test]
    fn a_buffer_holds_two_whole_frames_of_every_universe_whatever_the_format_says() {
        let mut events = Dmx::buffer(&FORMAT);
        for universe in 1..=UNIVERSES as u16 {
            for channel in 0..CHANNELS as u16 {
                assert!(events.push(set(0, channel, 1).with_universe(universe)));
                assert!(events.push(set(1, channel, 2).with_universe(universe)));
            }
        }
        assert_eq!((events.len(), events.dropped()), (EVENTS_PER_BLOCK, 0));
        assert!(!events.push(set(2, 0, 3)), "one more is past it");
    }

    #[test]
    fn the_latest_level_on_a_channel_takes_precedence() {
        let mut events = Dmx::buffer(&FORMAT);
        events.push(set(30, 0, 10));
        events.push(set(5, 0, 200));
        events.push(set(9, 1, 7));
        let mut universe = Universe::new(1);
        universe.apply(&events);
        assert_eq!(universe.levels[..3], [10, 7, 0], "frame 30 is later than frame 5");
    }

    #[test]
    fn on_one_frame_the_source_connected_last_wins() {
        let (mut first, mut second, mut input) = (Dmx::buffer(&FORMAT), Dmx::buffer(&FORMAT), Dmx::buffer(&FORMAT));
        first.push(set(12, 0, 100));
        second.push(set(12, 0, 255));
        Dmx::merge(&mut input, &first, 64);
        Dmx::merge(&mut input, &second, 64);
        let mut universe = Universe::new(1);
        universe.apply(&input);
        assert_eq!(universe.levels[0], 255);
    }

    #[test]
    fn other_universes_and_channels_past_the_end_are_left_alone() {
        let mut events = Dmx::buffer(&FORMAT);
        events.push(DmxEvent {
            offset: 0,
            universe: 2,
            channel: 0,
            level: 9,
        });
        events.push(set(0, 600, 9));
        let mut universe = Universe::new(1);
        universe.apply(&events);
        assert_eq!(universe, Universe::new(1));
    }
}
