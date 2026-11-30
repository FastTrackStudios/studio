//! The timeline as a media kind: how the transport tells other processors
//! where each frame of the block sits on the timeline.
//!
//! The transport's processor writes a [`TimelineEvent`] at the block's first
//! frame, and another on any frame where the playhead jumps (a loop going
//! round). Each says where the playhead is on that frame and how it moves
//! from there. Because they're events on a port, the graph delays them like
//! MIDI when a path needs compensating, and a follower still knows where
//! every frame is: [`Follow`] carries the last run over into the next block.

use processor::{Event, EventDelay, Events, Format, Media};
use time::Samples;

/// The timeline kind, for `Port::output::<Timeline>(..)`. One transport
/// feeds an input: two timelines into one have no single meaning.
pub struct Timeline;

/// From this frame of the block on, until the next event: where the
/// playhead is, and what's playing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineEvent {
    pub offset: u32,
    /// The playhead on this frame. While playing it moves a sample a frame.
    pub position: Samples,
    pub playing: bool,
    pub bpm: f64,
    pub metronome: bool,
}

impl Event for TimelineEvent {
    fn offset(&self) -> u32 {
        self.offset
    }
    fn at(self, offset: u32) -> Self {
        Self { offset, ..self }
    }
}

impl Media for Timeline {
    const NAME: &'static str = "timeline";
    const FAN_IN: bool = false;
    type Buffer = Events<TimelineEvent>;
    type Delay = EventDelay<TimelineEvent>;

    fn buffer(format: &Format) -> Self::Buffer {
        Events::with_capacity(format.events as usize)
    }
    fn clear(buffer: &mut Self::Buffer, _: u32) {
        buffer.clear();
    }
    /// With one source per input, this is a copy.
    fn merge(into: &mut Self::Buffer, from: &Self::Buffer, _: u32) {
        into.merge(from);
    }
    fn delay_line(frames: u32, format: &Format) -> Self::Delay {
        EventDelay::new(frames, format.events as usize)
    }
    fn delay(line: &mut Self::Delay, buffer: &mut Self::Buffer, frames: u32) {
        line.apply(buffer, frames);
    }
}

/// A run of frames in one block that sit on the timeline the same way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run {
    /// The run's first frame in the block…
    pub offset: u32,
    /// …and how many frames it holds.
    pub frames: u32,
    /// The playhead on the run's first frame.
    pub position: Samples,
    pub playing: bool,
    pub bpm: f64,
    pub metronome: bool,
}

impl Run {
    fn from(event: &TimelineEvent) -> Run {
        Run {
            offset: event.offset,
            frames: 0,
            position: event.position,
            playing: event.playing,
            bpm: event.bpm,
            metronome: event.metronome,
        }
    }
}

/// What a processor that follows the transport keeps between blocks: the
/// run the last block ended in, moved on to the start of the next.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Follow {
    carried: Option<Run>,
}

impl Follow {
    /// Call `each` with every run of a block of `frames`, in order, covering
    /// the block from its first frame (or from the first event, before the
    /// transport has been heard from at all). Real-time safe.
    pub fn block(&mut self, events: &Events<TimelineEvent>, frames: u32, mut each: impl FnMut(Run)) {
        let mut current = self.carried;
        for event in events.iter().filter(|event| event.offset < frames) {
            if let Some(run) = current.filter(|run| event.offset > run.offset) {
                each(Run {
                    frames: event.offset - run.offset,
                    ..run
                });
            }
            current = Some(Run::from(event));
        }
        self.carried = current.map(|run| {
            let run = Run {
                frames: frames - run.offset,
                ..run
            };
            each(run);
            let moved = if run.playing { i64::from(run.frames) } else { 0 };
            Run {
                offset: 0,
                frames: 0,
                position: Samples(run.position.0.saturating_add(moved)),
                ..run
            }
        });
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::{vec, vec::Vec};

    use super::*;

    fn at(offset: u32, position: i64, playing: bool) -> TimelineEvent {
        TimelineEvent {
            offset,
            position: Samples(position),
            playing,
            bpm: 120.0,
            metronome: true,
        }
    }

    fn events(list: &[TimelineEvent]) -> Events<TimelineEvent> {
        let mut events = Events::with_capacity(8);
        list.iter().for_each(|event| assert!(events.push(*event)));
        events
    }

    /// (offset, frames, position, playing) of each run.
    fn runs(follow: &mut Follow, list: &[TimelineEvent], frames: u32) -> Vec<(u32, u32, i64, bool)> {
        let mut runs = vec![];
        follow.block(&events(list), frames, |run| {
            runs.push((run.offset, run.frames, run.position.0, run.playing))
        });
        runs
    }

    #[test]
    fn a_jump_inside_a_block_splits_it_into_two_runs() {
        let mut follow = Follow::default();
        assert_eq!(
            runs(&mut follow, &[at(0, 1_000, true), at(40, 0, true)], 64),
            [(0, 40, 1_000, true), (40, 24, 0, true)]
        );
    }

    #[test]
    fn a_block_with_no_event_carries_on_from_the_last() {
        let mut follow = Follow::default();
        runs(&mut follow, &[at(0, 1_000, true), at(40, 0, true)], 64);
        assert_eq!(runs(&mut follow, &[], 64), [(0, 64, 24, true)], "24 frames after the jump to 0");
        let mut stopped = Follow::default();
        runs(&mut stopped, &[at(0, 500, false)], 64);
        assert_eq!(runs(&mut stopped, &[], 64), [(0, 64, 500, false)], "a stopped playhead stays put");
    }

    #[test]
    fn a_delayed_timeline_still_covers_every_frame() {
        // Delayed by 10 frames, a block's event lands on frame 10, and the
        // frames before it belong to the run the last block ended in.
        let mut follow = Follow::default();
        runs(&mut follow, &[at(10, 0, true)], 64);
        assert_eq!(runs(&mut follow, &[at(10, 64, true)], 64), [(0, 10, 54, true), (10, 54, 64, true)]);
    }

    #[test]
    fn before_the_transport_is_heard_from_there_is_nothing() {
        let mut follow = Follow::default();
        assert_eq!(runs(&mut follow, &[], 64), []);
        assert_eq!(runs(&mut follow, &[at(5, 0, true)], 64), [(5, 59, 0, true)]);
    }

    #[test]
    fn events_on_one_frame_leave_the_last_one_standing() {
        let mut follow = Follow::default();
        assert_eq!(runs(&mut follow, &[at(0, 0, false), at(0, 7, true)], 8), [(0, 8, 7, true)]);
    }

    #[test]
    fn a_timeline_input_takes_one_transport_and_a_delay_moves_it_later() {
        assert!(!processor::Kind::of::<Timeline>().fan_in());
        let format = Format {
            max_frames: 64,
            channels: 0,
            events: 4,
        };
        let (mut line, mut block) = (Timeline::delay_line(10, &format), Timeline::buffer(&format));
        block.push(at(0, 0, true));
        Timeline::delay(&mut line, &mut block, 64);
        assert_eq!(block.as_slice(), [at(10, 0, true)]);
    }
}
