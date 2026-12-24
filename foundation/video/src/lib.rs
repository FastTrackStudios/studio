//! Video as a media kind. What flows through a port is a **handle** to a
//! frame, on the engine frame it's to be shown at, never the pixels: frames
//! live in a pool allocated up front, and processors pass handles.
//!
//! An input takes one source. Two pictures into one input have no single
//! meaning (overlay? which on top?), so a compositor declares two inputs,
//! and connecting a second source to one input is refused when the graph is
//! built. A delay shows each frame that many engine frames later.
//!
//! Also here, what every video crate shares: a video's [`FrameRate`] (moved
//! from `video-device`) and the [`FramePool`] the frames live in ([`pool`]).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod pool;

pub use pool::{FramePool, FrameRead, Writing, rgba};
use processor::{Event, EventDelay, Events, Format, Media};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Frames per second as a fraction, so 29.97 is exactly `30000 / 1001`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct FrameRate {
    /// Frames …
    pub frames: u32,
    /// … per this many seconds.
    pub per: u32,
}

/// How close to a frame's start a time must be to count as on it: a
/// millionth of a frame, far below anything a person or an `f64` second
/// position can tell apart, far above the rounding in `n / rate * rate`.
pub const ON_A_FRAME: f64 = 1e-6;

impl FrameRate {
    pub const FILM: FrameRate = FrameRate::new(24, 1);
    pub const PAL: FrameRate = FrameRate::new(25, 1);
    /// 29.97.
    pub const NTSC: FrameRate = FrameRate::new(30_000, 1_001);
    pub const THIRTY: FrameRate = FrameRate::new(30, 1);
    pub const FIFTY: FrameRate = FrameRate::new(50, 1);
    /// 59.94.
    pub const NTSC_SIXTY: FrameRate = FrameRate::new(60_000, 1_001);
    pub const SIXTY: FrameRate = FrameRate::new(60, 1);

    pub const fn new(frames: u32, per: u32) -> FrameRate {
        FrameRate { frames, per }
    }

    /// Neither part zero, and no faster than 1,000 frames a second.
    pub const fn is_valid(self) -> bool {
        self.frames > 0 && self.per > 0 && self.frames / self.per <= 1_000
    }

    /// Frames a second, as a number.
    pub fn fps(self) -> f64 {
        f64::from(self.frames) / f64::from(self.per)
    }

    /// When frame `n` starts, in seconds.
    pub fn seconds(self, n: i64) -> f64 {
        n as f64 * f64::from(self.per) / f64::from(self.frames)
    }

    /// When frame `n` starts, in nanoseconds, exactly.
    pub const fn nanos(self, n: u64) -> u64 {
        (n as u128 * self.per as u128 * 1_000_000_000 / self.frames as u128) as u64
    }

    /// The frame showing at `seconds`: the last one to have started, a time
    /// within [`ON_A_FRAME`] of a frame's start counting as that frame.
    pub fn frame_at(self, seconds: f64) -> i64 {
        floor(self.frames_in(seconds) + ON_A_FRAME) as i64
    }

    /// `seconds` in frames, not rounded.
    pub fn frames_in(self, seconds: f64) -> f64 {
        seconds * f64::from(self.frames) / f64::from(self.per)
    }

    /// Whether `seconds` is (within [`ON_A_FRAME`]) the start of a frame.
    pub fn is_on_a_frame(self, seconds: f64) -> bool {
        let frames = self.frames_in(seconds);
        (frames - round(frames)).abs() <= ON_A_FRAME
    }

    /// The frames counted in a second of timecode: 30 at 29.97 (counted
    /// without dropping), 24 at 23.976.
    pub fn timecode_base(self) -> u32 {
        round(self.fps()) as u32
    }
}

/// `f64::floor` without `std`, for the frame numbers a timeline holds.
pub fn floor(x: f64) -> f64 {
    let whole = x as i64 as f64;
    if whole > x { whole - 1.0 } else { whole }
}

/// `f64::round` without `std`: halves away from zero don't arise here.
pub fn round(x: f64) -> f64 {
    floor(x + 0.5)
}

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
    fn a_rate_is_exact_and_frames_start_where_they_should() {
        assert_eq!(
            FrameRate::NTSC.nanos(30_000),
            1_001_000_000_000,
            "30,000 frames at 29.97 are 1,001 s"
        );
        assert_eq!(FrameRate::PAL.frame_at(0.04), 1, "a time on a frame's start is that frame");
        assert_eq!(FrameRate::PAL.frame_at(0.0399), 0);
        assert_eq!(FrameRate::NTSC.frame_at(FrameRate::NTSC.seconds(1_799)), 1_799);
        assert_eq!(FrameRate::FILM.frame_at(-0.01), -1);
        assert!(FrameRate::NTSC.is_on_a_frame(FrameRate::NTSC.seconds(7)));
        assert!(!FrameRate::PAL.is_on_a_frame(0.05));
        assert_eq!((FrameRate::NTSC.timecode_base(), FrameRate::PAL.timecode_base()), (30, 25));
        assert!(!FrameRate::new(0, 1).is_valid() && !FrameRate::new(30, 0).is_valid() && FrameRate::NTSC.is_valid());
    }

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
