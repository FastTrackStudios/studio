//! A live tap, called by hand: what went in comes out of its reader, the
//! last frames oldest first; a reader that's late or gone never blocks a
//! block, the ring overwrites and counts the blocks no one read; silence
//! isn't heard; nothing is allocated in a block.

use audio::Audio;
use live_tap::live_tap;
use processor::{Format, Rig};
use time::{Block, SampleRate};

architect::rt::count_allocations!();

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 100;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// `blocks` blocks of frame `n` on the left at `n`, on the right at `-n`,
/// through a tap keeping `capacity` frames (silence instead when `silent`).
fn fed(capacity: usize, blocks: u64, silent: bool) -> live_tap::TapReader {
    let (mut node, reader) = live_tap(capacity);
    let mut rig = Rig::new(&node, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    for _ in 0..blocks {
        rig.clear_inputs(FRAMES);
        let input = rig.input::<Audio>(0).unwrap();
        for k in 0..FRAMES as usize {
            let n = if silent { 0.0 } else { (block.start as usize + k) as f32 };
            input.channel_mut(0)[k] = n;
            input.channel_mut(1)[k] = -n;
        }
        architect::rt::assert_no_alloc(|| rig.run(&mut node, &block));
        block = block.next();
    }
    reader
}

#[test]
fn its_last_frames_come_out_oldest_first() {
    let reader = fed(1_000, 3, false);
    let last = reader.last(5);
    assert_eq!(last, [295.0, -295.0, 296.0, -296.0, 297.0, -297.0, 298.0, -298.0, 299.0, -299.0]);
    assert_eq!(reader.last(10_000).len(), 2 * 300, "no more than it took in");
    let counts = reader.counts();
    assert_eq!(
        (counts.written, counts.heard, counts.since_sound, counts.dropped_blocks),
        (300, 300, 0, 0)
    );
}

#[test]
fn a_reader_late_or_gone_never_blocks_the_ring_overwrites_and_counts() {
    // Keeps 250 frames, fed 1,000 with no reader: every block after the
    // first two and a half wrote over frames no one read.
    let reader = fed(250, 10, false);
    let counts = reader.counts();
    assert_eq!(counts.written, 1_000);
    assert_eq!(counts.dropped_blocks, 8, "blocks 3 to 10 wrote over unread frames");
    let last = reader.last(1_000);
    assert_eq!(last.len(), 2 * 250, "what it keeps: the newest");
    assert_eq!((last[0], last[last.len() - 2]), (750.0, 999.0));
}

#[test]
fn silence_is_taken_in_and_not_heard() {
    let counts = fed(1_000, 4, true).counts();
    assert_eq!((counts.written, counts.heard, counts.since_sound), (400, 0, 400));
}

/// Sound, silence, and a ring too small for what it is fed (so it
/// overwrites): a block allocates nothing (`fed` counts the allocator
/// around every run).
#[test]
fn a_block_allocates_nothing_whether_the_ring_has_room_or_overwrites() {
    let _ = fed(1_000, 20, false);
    let _ = fed(150, 20, false);
    let _ = fed(150, 20, true);
}
