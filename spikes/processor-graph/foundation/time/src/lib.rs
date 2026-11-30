//! Time for real-time work. Every kind of media in the engine (audio, MIDI,
//! DMX, video) is timed on one clock, counted in frames at the engine's
//! sample rate, so a cue and a downbeat written on the same frame happen on
//! the same frame.
#![no_std]
#![forbid(unsafe_code)]

/// Frames per second: the engine's clock rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleRate(pub u32);

impl SampleRate {
    /// How long `frames` last, in nanoseconds.
    pub const fn nanos(self, frames: u32) -> u64 {
        if self.0 == 0 {
            return 0;
        }
        frames as u64 * 1_000_000_000 / self.0 as u64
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
        if at >= self.start && at < self.end() { Some((at - self.start) as u32) } else { None }
    }

    /// How long the block lasts: the time a processor has to finish it.
    pub const fn budget_nanos(&self) -> u64 {
        self.rate.nanos(self.frames)
    }

    /// The block that follows this one, the same length.
    pub const fn next(&self) -> Block {
        Block { start: self.end(), ..*self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: SampleRate = SampleRate(48_000);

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
        assert_eq!(Block::new(0, 64, SampleRate(0)).budget_nanos(), 0, "no rate, no budget, no division by zero");
    }

    #[test]
    fn blocks_follow_each_other_without_a_gap() {
        let block = Block::new(0, 64, RATE);
        assert_eq!(block.next(), Block::new(64, 64, RATE));
        assert_eq!(block.next().next().start, 128);
    }
}
