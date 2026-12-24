//! Where a message lands on the audio clock: the rule, as pure functions.
//!
//! **The rule.** Every message is stamped with the [`Clock`](crate::Clock)
//! as it arrives. The audio thread reads a block's messages when the block
//! starts: those that arrived since the previous block started. Each lands
//! as far into the block as it arrived into that window, so a message is
//! played one block after it arrived and the spacing between messages is
//! kept: it is never early, and while blocks come on time it is late by
//! one block, no more and no less (jitter is the clock's, not a block's).
//! One that would land past the block's end (a block that came late) goes
//! on its last frame, still after it arrived.
//!
//! Going out it's the same rule the other way: a message the graph makes
//! at a frame of a block leaves one block after that block started, plus
//! its frame's time.
//!
//! The backend's own timestamps aren't used: each counts from somewhere
//! else (CoreMIDI from boot, ALSA from its queue's start, WinMM from the
//! port's opening).

/// `frames` at `rate`, in microseconds.
pub fn frames_us(frames: u32, rate: u32) -> u64 {
    u64::from(frames) * 1_000_000 / u64::from(rate.max(1))
}

/// The frame of the block (0 to `frames` − 1) a message that arrived at
/// `at_us` lands on, the block's window having opened at `window_us` (when
/// the block before it started).
pub fn offset_in_block(at_us: u64, window_us: u64, frames: u32, rate: u32) -> u32 {
    let since = u128::from(at_us.saturating_sub(window_us));
    let frame = since * u128::from(rate) / 1_000_000;
    u32::try_from(frame).unwrap_or(u32::MAX).min(frames.saturating_sub(1))
}

/// When a message made at `offset` in a block that started at `block_us`
/// leaves: one block later, plus its frame's time.
pub fn due_us(block_us: u64, offset: u32, frames: u32, rate: u32) -> u64 {
    block_us + frames_us(frames, rate) + frames_us(offset.min(frames), rate)
}

/// How many bytes a message with this status byte has (sysex: none here;
/// it isn't carried).
pub fn message_len(status: u8) -> usize {
    match status {
        0x80..=0xbf | 0xe0..=0xef | 0xf2 => 3,
        0xc0..=0xdf | 0xf1 | 0xf3 => 2,
        0xf0 | 0xf7 => 0,
        0xf4..=0xff => 1,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;
    /// 480 frames at 48 kHz: a 10 ms block.
    const BLOCK: u32 = 480;

    #[test]
    fn a_message_lands_as_far_into_the_block_as_it_arrived_into_the_window() {
        // The window opened at 1_000 µs (the block before started then).
        assert_eq!(offset_in_block(1_000, 1_000, BLOCK, RATE), 0);
        assert_eq!(offset_in_block(3_500, 1_000, BLOCK, RATE), 120, "2.5 ms in: 120 frames");
        assert_eq!(offset_in_block(10_999, 1_000, BLOCK, RATE), 479);
    }

    #[test]
    fn two_messages_keep_their_spacing() {
        let (a, b) = (
            offset_in_block(2_000, 1_000, BLOCK, RATE),
            offset_in_block(6_000, 1_000, BLOCK, RATE),
        );
        assert_eq!(b - a, 192, "4 ms apart is 192 frames apart");
    }

    #[test]
    fn a_late_block_puts_what_would_spill_on_its_last_frame_and_nothing_before_its_window() {
        assert_eq!(
            offset_in_block(25_000, 1_000, BLOCK, RATE),
            BLOCK - 1,
            "a block that came 14 ms late"
        );
        assert_eq!(offset_in_block(500, 1_000, BLOCK, RATE), 0, "before the window: its first frame");
    }

    #[test]
    fn going_out_a_message_leaves_one_block_after_its_block_plus_its_frame() {
        assert_eq!(due_us(50_000, 0, BLOCK, RATE), 60_000);
        assert_eq!(due_us(50_000, 240, BLOCK, RATE), 65_000);
    }

    #[test]
    fn in_and_out_round_trip_to_the_same_spacing() {
        // Arrived 2.5 ms into the window opening at 0; played at frame 120
        // of the block that starts at 10 ms; sent on, it leaves at 22.5 ms:
        // two blocks after it arrived, its spacing kept.
        let offset = offset_in_block(2_500, 0, BLOCK, RATE);
        assert_eq!(due_us(10_000, offset, BLOCK, RATE), 22_500);
    }

    #[test]
    fn message_lengths_follow_the_status_byte() {
        assert_eq!(
            [
                message_len(0x90),
                message_len(0xc3),
                message_len(0xf8),
                message_len(0xf2),
                message_len(0xf0)
            ],
            [3, 2, 1, 3, 0]
        );
    }
}
