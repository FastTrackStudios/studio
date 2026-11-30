//! Time, in the units Studio counts it in: [`Samples`] at a [`SampleRate`],
//! [`Seconds`] and [`Beats`]. Plain values and pure conversions, so the
//! engine, the screens and every test agree on them; [`Block`], the stretch
//! of the engine's clock a processor is handed; and [`Clock`], the one way
//! code reads the time, so it's handed in and a test can fake it.
//!
//! Every kind of media in the engine (audio, MIDI, DMX, video) is timed on
//! one clock, counted in frames at the engine's sample rate, so a cue and a
//! downbeat written on the same frame happen on the same frame.
//!
//! Beats become seconds through a tempo, which is the tempo map's job
//! (`tempo-map`), not this crate's. This crate grows as the steps need it;
//! every crate in the workspace recompiles when it does, so it grows slowly.
#![no_std]
#![forbid(unsafe_code)]

use core::{
    num::NonZeroU32,
    ops::{Add, Sub},
};

/// A position or a length in samples, at some [`SampleRate`]. Negative
/// before the start (pre-roll).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Samples(pub i64);

/// Time in seconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Seconds(pub f64);

/// Musical time, in beats (quarter notes) from the start.
#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Beats(pub f64);

macro_rules! add_and_subtract {
    ($($unit:ty),*) => {$(
        impl Add for $unit {
            type Output = Self;
            fn add(self, other: Self) -> Self {
                Self(self.0 + other.0)
            }
        }
        impl Sub for $unit {
            type Output = Self;
            fn sub(self, other: Self) -> Self {
                Self(self.0 - other.0)
            }
        }
    )*};
}
add_and_subtract!(Samples, Seconds, Beats);

/// What can go wrong making a time value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TimeError {
    #[error("a sample rate can't be zero")]
    ZeroSampleRate,
}

/// How many samples make a second: the engine's clock rate. Never zero, so
/// converting never divides by zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(try_from = "u32", into = "u32")
)]
pub struct SampleRate(NonZeroU32);

impl TryFrom<u32> for SampleRate {
    type Error = TimeError;
    fn try_from(hz: u32) -> Result<Self, TimeError> {
        Self::new(hz)
    }
}

impl From<SampleRate> for u32 {
    fn from(rate: SampleRate) -> u32 {
        rate.hz()
    }
}

impl SampleRate {
    pub const fn new(hz: u32) -> Result<Self, TimeError> {
        match NonZeroU32::new(hz) {
            Some(hz) => Ok(Self(hz)),
            None => Err(TimeError::ZeroSampleRate),
        }
    }

    /// For constants, where a zero fails to compile: `const RATE: SampleRate
    /// = SampleRate::constant(48_000)`. A rate from outside goes through
    /// [`new`](Self::new).
    pub const fn constant(hz: u32) -> Self {
        match Self::new(hz) {
            Ok(rate) => rate,
            Err(_) => panic!("a sample rate can't be zero"),
        }
    }

    pub const fn hz(self) -> u32 {
        self.0.get()
    }

    /// How long `frames` last, in nanoseconds.
    pub const fn nanos(self, frames: u32) -> u64 {
        frames as u64 * 1_000_000_000 / self.hz() as u64
    }

    /// How long `samples` last at this rate.
    pub fn seconds(self, samples: Samples) -> Seconds {
        Seconds(samples.0 as f64 / f64::from(self.hz()))
    }

    /// The sample nearest `seconds`, halves away from zero. Beyond the range
    /// of an `i64` it stops at the end of the range; not a number is zero.
    pub fn samples(self, seconds: Seconds) -> Samples {
        Samples(nearest(seconds.0 * f64::from(self.hz())))
    }
}

/// The nearest whole number, halves away from zero. `f64::round` isn't in
/// `core`; `as` saturates and turns NaN into 0.
fn nearest(x: f64) -> i64 {
    let whole = x as i64;
    let fraction = x - whole as f64;
    if fraction >= 0.5 {
        whole.saturating_add(1)
    } else if fraction <= -0.5 {
        whole.saturating_sub(1)
    } else {
        whole
    }
}

/// One block of time, handed to every processor at once: where it starts on
/// the engine's clock, and how many frames it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    /// The clock's position at the block's first frame.
    pub start: u64,
    pub frames: u32,
    pub rate: SampleRate,
}

impl Block {
    /// The block that starts at `start`.
    pub const fn new(start: u64, frames: u32, rate: SampleRate) -> Block {
        Block { start, frames, rate }
    }

    /// The position just after the block's last frame.
    pub const fn end(&self) -> u64 {
        self.start + self.frames as u64
    }

    /// Where `at` falls inside this block, if it does: the offset an event
    /// at that position carries.
    pub const fn offset_of(&self, at: u64) -> Option<u32> {
        if at >= self.start && at < self.end() {
            Some((at - self.start) as u32)
        } else {
            None
        }
    }

    /// How long the block lasts: the time a processor has to finish it.
    pub const fn budget_nanos(&self) -> u64 {
        self.rate.nanos(self.frames)
    }

    /// The block that follows this one, the same length.
    pub const fn next(&self) -> Block {
        Block {
            start: self.end(),
            ..*self
        }
    }
}

/// The one way code reads the time. It's handed in, never fetched, so the
/// time is a parameter: a test hands over a `FakeClock` (the `fake`
/// feature) and says what time it is.
#[architect::service(fake)]
pub trait Clock {
    /// How long since this clock started. Never less than the last answer.
    // Read often, and cheap: a span for every read would be noise.
    #[traced(skip)]
    fn elapsed(&self) -> Seconds;
}

/// What every [`Clock`] promises. Each implementation's tests run these,
/// fakes included, so no implementation can drift from the others.
pub mod conformance {
    use super::{Clock, Seconds};

    /// Panics, naming the broken promise, if `clock` doesn't keep them.
    pub fn clock(clock: &impl Clock) {
        let first = clock.elapsed();
        assert!(first >= Seconds(0.0), "a clock starts at zero or later, not {first:?}");
        let mut last = first;
        for _ in 0..1_000 {
            let now = clock.elapsed();
            assert!(now >= last, "a clock never goes backwards: {now:?} after {last:?}");
            last = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate(hz: u32) -> SampleRate {
        SampleRate::new(hz).unwrap()
    }

    #[test]
    fn a_sample_rate_of_zero_is_refused() {
        assert_eq!(SampleRate::new(0), Err(TimeError::ZeroSampleRate));
        assert_eq!(rate(48_000).hz(), 48_000);
    }

    #[test]
    fn samples_become_seconds() {
        assert_eq!(rate(48_000).seconds(Samples(48_000)), Seconds(1.0));
        assert_eq!(rate(44_100).seconds(Samples(-22_050)), Seconds(-0.5));
        assert_eq!(rate(96_000).seconds(Samples(0)), Seconds(0.0));
    }

    #[test]
    fn seconds_become_the_nearest_sample() {
        assert_eq!(rate(48_000).samples(Seconds(0.5)), Samples(24_000));
        // At 2 Hz a quarter second is half a sample: halves go away from zero.
        assert_eq!(rate(2).samples(Seconds(0.25)), Samples(1));
        assert_eq!(rate(2).samples(Seconds(-0.25)), Samples(-1));
        assert_eq!(rate(2).samples(Seconds(0.2)), Samples(0));
        assert_eq!(rate(2).samples(Seconds(-0.2)), Samples(0));
    }

    #[test]
    fn what_isnt_a_time_still_becomes_a_sample() {
        assert_eq!(rate(48_000).samples(Seconds(f64::NAN)), Samples(0));
        assert_eq!(rate(48_000).samples(Seconds(f64::INFINITY)), Samples(i64::MAX));
        assert_eq!(rate(48_000).samples(Seconds(f64::NEG_INFINITY)), Samples(i64::MIN));
    }

    #[test]
    fn every_sample_survives_a_round_trip_through_seconds() {
        // A year at 192 kHz is about 6e12 samples, far inside f64's exact range.
        let year = 192_000 * 60 * 60 * 24 * 365;
        for hz in [44_100, 48_000, 88_200, 96_000, 192_000] {
            let rate = rate(hz);
            for n in (-1_000_000..1_000_000).step_by(997).chain([year, -year, year + 1]) {
                assert_eq!(rate.samples(rate.seconds(Samples(n))), Samples(n), "{n} samples at {hz} Hz");
            }
        }
    }

    const RATE: SampleRate = SampleRate::constant(48_000);

    #[test]
    fn a_position_has_an_offset_only_inside_its_block() {
        let block = Block::new(960, 64, RATE);
        assert_eq!(block.offset_of(960), Some(0));
        assert_eq!(block.offset_of(1_000), Some(40));
        assert_eq!(block.offset_of(1_023), Some(63));
        assert_eq!(block.offset_of(1_024), None, "the end belongs to the next block");
        assert_eq!(block.offset_of(959), None);
    }

    #[test]
    fn a_block_s_budget_is_its_own_length() {
        assert_eq!(Block::new(0, 256, RATE).budget_nanos(), 5_333_333);
        assert_eq!(Block::new(0, 1, rate(1)).budget_nanos(), 1_000_000_000);
        assert_eq!(
            Block::new(0, u32::MAX, rate(1)).budget_nanos(),
            u64::from(u32::MAX) * 1_000_000_000,
            "no overflow"
        );
    }

    #[test]
    fn blocks_follow_each_other_without_a_gap() {
        let block = Block::new(0, 64, RATE);
        assert_eq!(block.next(), Block::new(64, 64, RATE));
        assert_eq!(block.next().next().start, 128);
    }

    #[test]
    fn a_sample_rate_from_outside_is_checked() {
        assert_eq!(SampleRate::try_from(0), Err(TimeError::ZeroSampleRate));
        assert_eq!(u32::from(SampleRate::try_from(44_100).unwrap()), 44_100);
    }

    #[test]
    fn times_add_and_subtract() {
        assert_eq!(Samples(3) + Samples(4), Samples(7));
        assert_eq!(Seconds(1.5) - Seconds(0.5), Seconds(1.0));
        assert_eq!(Beats(4.0) - Beats(6.0), Beats(-2.0));
    }

    #[test]
    fn a_fake_clock_keeps_the_promises() {
        let fake = FakeClock::new();
        let mut ticks = 0_u32;
        fake.on_elapsed(move || {
            ticks += 1;
            Seconds(f64::from(ticks) / 1_000.0)
        });
        conformance::clock(&fake);
    }

    #[test]
    #[should_panic(expected = "never goes backwards")]
    fn a_clock_that_goes_backwards_fails_conformance() {
        let fake = FakeClock::new();
        let mut ticks = 0_u32;
        fake.on_elapsed(move || {
            ticks += 1;
            Seconds(if ticks == 3 { 0.0 } else { f64::from(ticks) })
        });
        conformance::clock(&fake);
    }
}
