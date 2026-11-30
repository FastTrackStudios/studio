//! Video as a media kind. What flows through a port is a **handle** to a
//! frame, on the engine frame it's to be shown at, never the pixels: frames
//! live in a pool allocated up front, and processors pass handles.
//!
//! An input takes one source. Two pictures into one input have no single
//! meaning (overlay? which on top?), so a compositor declares two inputs,
//! and connecting a second source to one input is refused when the graph is
//! built. A delay shows each frame that many engine frames later.
#![no_std]
#![forbid(unsafe_code)]

use processor::{Event, EventDelay, Events, Format, Media};

/// The video kind, for `Port::input::<Video>(..)`.
pub struct Video;

/// A frame in the pool. Whoever owns the pool keeps a frame alive for as
/// long as a handle to it can be in flight, the graph's latency included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FrameHandle(pub u32);

/// A frame to show, from a frame of the block on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameEvent {
    pub offset: u32,
    pub frame: FrameHandle,
}

impl Event for FrameEvent {
    fn offset(&self) -> u32 {
        self.offset
    }
    fn at(self, offset: u32) -> FrameEvent {
        FrameEvent { offset, ..self }
    }
}

impl Media for Video {
    const NAME: &'static str = "video";
    const FAN_IN: bool = false;
    type Buffer = Events<FrameEvent>;
    type Delay = EventDelay<FrameEvent>;

    fn buffer(format: &Format) -> Events<FrameEvent> {
        Events::with_capacity(format.events as usize)
    }
    fn clear(buffer: &mut Events<FrameEvent>, _: u32) {
        buffer.clear();
    }
    /// With one source per input, this is a copy.
    fn merge(into: &mut Events<FrameEvent>, from: &Events<FrameEvent>, _: u32) {
        into.merge(from);
    }
    fn delay_line(frames: u32, format: &Format) -> EventDelay<FrameEvent> {
        EventDelay::new(frames, format.events as usize)
    }
    fn delay(line: &mut EventDelay<FrameEvent>, buffer: &mut Events<FrameEvent>, frames: u32) {
        line.apply(buffer, frames);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_input_takes_one_source() {
        assert!(!processor::Kind::of::<Video>().fan_in());
    }

    #[test]
    fn a_delayed_frame_is_shown_later_not_dropped() {
        let format = Format {
            max_frames: 64,
            channels: 0,
            events: 4,
        };
        let (mut line, mut block) = (Video::delay_line(48, &format), Video::buffer(&format));
        block.push(FrameEvent {
            offset: 30,
            frame: FrameHandle(7),
        });
        Video::delay(&mut line, &mut block, 64);
        assert!(block.is_empty());
        Video::delay(&mut line, &mut block, 64);
        assert_eq!(
            block.as_slice(),
            [FrameEvent {
                offset: 14,
                frame: FrameHandle(7)
            }]
        );
    }
}
