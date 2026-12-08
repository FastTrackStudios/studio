extern crate std;

use alloc::vec::Vec;

use time::{Block, SampleRate};

use super::*;

// ── the player's contract ─────────────────────────────────────────────

fn block(start: u64, frames: u32) -> Block {
    Block {
        start,
        frames,
        rate: SampleRate::constant(48_000),
    }
}

/// The plan's gate, at the contract level: a cue at bar 9 beat 1 at 120 bpm
/// in 4/4 is at frame 768,000. At 30, 40 and 44 Hz and blocks of 64, 256
/// and 1,024, exactly one DMX frame's span holds it, every frame is made
/// once, and the frame that shows it starts at or before it.
#[test]
fn every_dmx_frame_is_made_once_and_one_holds_the_downbeat() {
    let downbeat = 768_000;
    for hz in [30, 40, 44] {
        for size in [64_u32, 256, 1024] {
            let mut frames: Vec<DmxFrame> = Vec::new();
            let mut start = downbeat - 48_000;
            while start < downbeat + 48_000 {
                frames.extend(frames_in(&block(start, size), hz));
                start += u64::from(size);
            }
            assert!(
                frames.windows(2).all(|w| w[1].index == w[0].index + 1),
                "{hz} Hz, {size}: no frame skipped or repeated"
            );
            let holding: Vec<&DmxFrame> = frames
                .iter()
                .filter(|f| frame_start(f.index, 48_000, hz) <= downbeat && downbeat <= f.shows)
                .collect();
            assert_eq!(holding.len(), 1, "{hz} Hz, {size}");
        }
    }
}

#[test]
fn a_block_holds_the_frames_that_start_in_it() {
    // 40 Hz at 48 kHz: a frame every 1,200 frames.
    let frames: Vec<DmxFrame> = frames_in(&block(1_000, 1_500), 40).collect();
    assert_eq!(
        frames,
        [
            DmxFrame {
                index: 1,
                offset: 200,
                shows: 2_399
            },
            DmxFrame {
                index: 2,
                offset: 1_400,
                shows: 3_599
            }
        ]
    );
    assert_eq!(frames_in(&block(0, 64), 40).next().map(|f| f.offset), Some(0));
    assert_eq!(frames_in(&block(1, 64), 40).count(), 0);
}

#[test]
fn player_commands_are_checked() {
    assert_eq!(PlayerCommand::SetRate { hz: 60 }.check(), Err(PlayerError::BadRate { hz: 60 }));
    assert_eq!(
        PlayerCommand::SetMaster {
            class: Class::Song,
            level: 1.5
        }
        .check(),
        Err(PlayerError::BadLevel { level: 1.5 })
    );
    assert_eq!(PlayerCommand::Go.check(), Ok(()));
    assert_eq!(PORTS.len(), 3);
    assert_eq!(PORTS[0].name, TIMELINE, "the timeline first, as every player's");
}

#[test]
fn frames_on_the_timeline_start_where_the_timeline_says() {
    // A run from timeline sample 1,000 holds the frames starting at 1,200 and 2,400.
    let frames: Vec<DmxFrame> = frames_in_run(1_000, 1_500, 48_000, 40).collect();
    assert_eq!(
        frames.iter().map(|f| (f.index, f.offset)).collect::<Vec<_>>(),
        [(1, 200), (2, 1_400)]
    );
    // Before the start (pre-roll), frame 0 starts where the timeline reaches 0.
    let frames: Vec<DmxFrame> = frames_in_run(-100, 200, 48_000, 40).collect();
    assert_eq!(frames.iter().map(|f| (f.index, f.offset)).collect::<Vec<_>>(), [(0, 100)]);
}
