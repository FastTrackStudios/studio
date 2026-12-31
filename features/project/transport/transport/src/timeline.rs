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

use crate::{LoopRange, Meter};

/// The timeline kind, for `Port::output::<Timeline>(..)`. One transport
/// feeds an input: two timelines into one have no single meaning.
pub struct Timeline;

/// From this frame of the block on, until the next event: where the
/// playhead is, and what's playing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineEvent {
    pub offset: u32,
    /// The playhead on this frame: the sample it's on, or just past
    /// ([`fraction`](Self::fraction)). While playing it moves
    /// [`rate`](Self::rate) samples a frame.
    pub position: Samples,
    pub playing: bool,
    pub bpm: f64,
    /// How many quarter notes further into the song the playhead is than
    /// its time at [`bpm`](Self::bpm) makes it: 0 in a song at one tempo,
    /// what the tempo changes before here add up to in another.
    pub quarters_past: f64,
    pub metronome: bool,
    /// Samples of the timeline a frame while playing: 1, or a varispeed
    /// (following an outside player pulls it a little either way).
    pub rate: f64,
    /// How far past [`position`](Self::position) the playhead is, in part
    /// of a sample: 0 at rate 1. What a player that resamples reads from.
    pub fraction: f64,
    /// The song's time signature.
    pub meter: Meter,
    /// The loop playback goes round, while it does (playing, looping,
    /// not past its end): where a loop wrap will land.
    pub looping: Option<LoopRange>,
}

impl Default for TimelineEvent {
    /// Stopped at the start of the timeline, at 120 bpm in 4/4, rate 1.
    fn default() -> Self {
        TimelineEvent {
            offset: 0,
            position: Samples(0),
            playing: false,
            bpm: 120.0,
            quarters_past: 0.0,
            metronome: false,
            rate: 1.0,
            fraction: 0.0,
            meter: Meter::COMMON,
            looping: None,
        }
    }
}

impl TimelineEvent {
    /// Where the playhead is, exactly: [`position`](Self::position) and
    /// [`fraction`](Self::fraction).
    pub fn exact(&self) -> f64 {
        self.position.0 as f64 + self.fraction
    }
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
        into.copy_from_source(from);
    }
    fn delay_line(frames: u32, format: &Format) -> Self::Delay {
        EventDelay::new(frames, format.events as usize)
    }
    fn delay(line: &mut Self::Delay, buffer: &mut Self::Buffer, frames: u32) {
        // Dynamics observe the start of playback even while the first
        // samples are still travelling to this insert. Automation follows
        // the compensated events exactly as before.
        buffer.remember_start();
        line.apply(buffer, frames);
    }

    const PARTS: bool = true;
    fn part(into: &mut Self::Buffer, from: &Self::Buffer, at: u32, frames: u32) {
        into.take_part(from, at, frames);
    }
    fn join(into: &mut Self::Buffer, from: &Self::Buffer, at: u32, _: u32) {
        into.put_part(from, at);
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
    /// What the song's tempo changes add ([`TimelineEvent::quarters_past`]).
    pub quarters_past: f64,
    pub metronome: bool,
    /// Samples of the timeline a frame while playing ([`TimelineEvent::rate`]).
    pub rate: f64,
    /// How far past [`position`](Self::position) the run's first frame is.
    pub fraction: f64,
    /// The song's time signature ([`TimelineEvent::meter`]).
    pub meter: Meter,
    /// The loop being played round ([`TimelineEvent::looping`]).
    pub looping: Option<LoopRange>,
}

impl Default for Run {
    /// No frames, on the [`TimelineEvent::default`] timeline.
    fn default() -> Self {
        Run::from(&TimelineEvent::default())
    }
}

impl Run {
    fn from(event: &TimelineEvent) -> Run {
        Run {
            offset: event.offset,
            frames: 0,
            position: event.position,
            playing: event.playing,
            bpm: event.bpm,
            quarters_past: event.quarters_past,
            metronome: event.metronome,
            rate: event.rate,
            fraction: event.fraction,
            meter: event.meter,
            looping: event.looping,
        }
    }

    /// Quarter notes from the song's start to the run's first frame, at
    /// `rate` samples a second: through the song's tempo changes.
    pub fn quarters(&self, rate: f64) -> f64 {
        self.quarters_at(self.exact(0), rate)
    }

    /// Quarter notes from the song's start to `sample`, counted at the
    /// run's tempo from where the run is.
    pub fn quarters_at(&self, sample: f64, rate: f64) -> f64 {
        if rate > 0.0 {
            sample * self.bpm / (60.0 * rate) + self.quarters_past
        } else {
            0.0
        }
    }

    /// Whether frame `n` of the run is sample `position + n` (rate 1, on a
    /// sample): what a player reading a sample a frame can play as it is.
    pub fn on_samples(&self) -> bool {
        !self.playing || (self.rate == 1.0 && self.fraction == 0.0)
    }

    /// Where frame `n` of the run is on the timeline, exactly.
    pub fn exact(&self, n: u32) -> f64 {
        let moved = if self.playing { f64::from(n) * self.rate } else { 0.0 };
        self.position.0 as f64 + self.fraction + moved
    }

    /// The first timeline sample at or past frame `n` of the run: frame
    /// `n` passes samples `reach(n)..reach(n + 1)` (none, or two, at a
    /// rate other than 1). A run ends where the next begins, so a player
    /// that reads samples by these never skips one or meets one twice.
    pub fn reach(&self, n: u32) -> i64 {
        if self.on_samples() {
            return self.position.0 + if self.playing { i64::from(n) } else { 0 };
        }
        ceil(self.exact(n))
    }

    /// The frame of the run that reaches `sample` (the first at or past
    /// it), kept inside the run.
    pub fn frame_reaching(&self, sample: i64) -> u32 {
        let last = i64::from(self.frames.saturating_sub(1));
        let k = if self.on_samples() {
            sample - self.position.0
        } else {
            ceil((sample as f64 - self.exact(0)) / self.rate)
        };
        k.clamp(0, last) as u32
    }
}

/// The least whole number at or past `x` (`no_std` has no `f64::ceil`). One
/// `x` is a rounding error past is that one: worked out from one run and from
/// the next, the same sample is the same.
fn ceil(x: f64) -> i64 {
    let x = x - 1e-6;
    let whole = x as i64;
    whole + i64::from((whole as f64) < x)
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
            if run.on_samples() {
                let moved = if run.playing { i64::from(run.frames) } else { 0 };
                return Run {
                    offset: 0,
                    frames: 0,
                    position: Samples(run.position.0.saturating_add(moved)),
                    ..run
                };
            }
            let next = run.exact(run.frames);
            let whole = next as i64 - i64::from((next as i64) as f64 > next);
            Run {
                offset: 0,
                frames: 0,
                position: Samples(whole),
                fraction: next - whole as f64,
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
            quarters_past: 0.0,
            metronome: true,
            rate: 1.0,
            fraction: 0.0,
            meter: Meter::COMMON,
            looping: None,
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

    /// As the transport says each block's start: worked out from the anchor,
    /// not from the block before.
    #[test]
    fn a_run_ends_on_the_sample_the_next_block_starts_on_at_any_speed() {
        for rate in [0.9, 1.01, 1.05, 1.1] {
            let run = |block: u64| {
                let exact = (block * 512) as f64 * rate;
                Run::from(&TimelineEvent {
                    rate,
                    fraction: exact - (exact as i64) as f64,
                    ..at(0, exact as i64, true)
                })
            };
            for block in 0..20_000 {
                assert_eq!(run(block).reach(512), run(block + 1).reach(0), "block {block} at {rate}");
            }
        }
    }

    #[test]
    fn at_a_varispeed_rate_blocks_meet_exactly_and_every_sample_is_reached_once() {
        let fast = TimelineEvent {
            rate: 1.001,
            fraction: 0.25,
            ..at(0, 1_000, true)
        };
        let mut follow = Follow::default();
        let mut seen: Vec<Run> = vec![];
        follow.block(&events(&[fast]), 512, |run| seen.push(run));
        // Four more blocks carried on from it, as a delayed timeline is.
        for _ in 0..4 {
            follow.block(&events(&[]), 512, |run| seen.push(run));
        }
        for pair in seen.windows(2) {
            assert!(
                (pair[0].exact(512) - pair[1].exact(0)).abs() < 1e-9,
                "the next block starts where this one ended"
            );
            assert_eq!(pair[0].reach(512), pair[1].reach(0));
        }
        let mut reached: Vec<i64> = vec![];
        for run in &seen {
            for n in 0..run.frames {
                reached.extend(run.reach(n)..run.reach(n + 1));
            }
        }
        let first = seen[0].reach(0);
        assert_eq!(first, 1_001, "1,000.25 reaches 1,001 first");
        assert_eq!(
            reached,
            (first..first + reached.len() as i64).collect::<Vec<_>>(),
            "each sample once, none skipped"
        );
        assert_eq!(reached.len() as i64, seen[4].reach(512) - first);
        // The frame that reaches a sample passes it.
        let run = seen[2];
        let sample = run.reach(300);
        let frame = run.frame_reaching(sample);
        assert!(run.exact(frame) >= sample as f64 && (frame == 0 || run.exact(frame - 1) < sample as f64));
    }

    #[test]
    fn at_rate_one_reach_is_the_position_and_frame() {
        let run = Run {
            frames: 64,
            ..Run::from(&at(0, 1_000, true))
        };
        assert_eq!((run.reach(0), run.reach(10), run.frame_reaching(1_010)), (1_000, 1_010, 10));
        assert_eq!(run.frame_reaching(5_000), 63, "kept inside the run");
        let stopped = Run {
            frames: 64,
            ..Run::from(&at(0, 1_000, false))
        };
        assert_eq!(
            (stopped.reach(0), stopped.reach(64)),
            (1_000, 1_000),
            "a stopped run reaches nothing"
        );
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
        assert_eq!(block.before_delay(), Some(at(0, 0, true)));
    }

    #[test]
    fn the_clock_stamp_survives_a_delay_longer_than_a_block() {
        let format = Format {
            max_frames: 128,
            channels: 2,
            events: 4,
        };
        let mut line = Timeline::delay_line(3968, &format);
        let mut scratch = Timeline::buffer(&format);
        let mut input = Timeline::buffer(&format);
        for index in 0..=31 {
            Timeline::clear(&mut scratch, 128);
            Timeline::clear(&mut input, 128);
            assert_eq!(input.before_delay(), None);
            let source = at(0, index * 128, index == 31);
            scratch.push(source);
            Timeline::delay(&mut line, &mut scratch, 128);
            Timeline::merge(&mut input, &scratch, 128);
            assert_eq!(input.before_delay(), Some(source));
        }
        assert_eq!(input.as_slice(), [at(0, 0, false)]);
    }
}
