//! The video outlet's `process` never allocates or frees, counted on the
//! thread that runs it, while a display reads what it keeps from another:
//! frames sent on frames of the block, several to a block, round and round
//! its ring.

architect::rt::count_allocations!();

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::VideoOutlet;
use processor::{Format, Rig};
use time::{Block, SampleRate};
use video::{FrameEvent, FrameHandle, Video};

/// Says the display is to stop, even when the test panics.
struct Over<'a>(&'a AtomicBool);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[test]
fn a_block_allocates_nothing_while_a_display_asks_which_frame_shows() {
    let (showing, mut outlet) = VideoOutlet::pair();
    let mut rig = Rig::new(
        &outlet,
        &Format {
            max_frames: 512,
            channels: 0,
            events: 8,
        },
    );
    let (done, asked) = (AtomicBool::new(false), AtomicU64::new(0));
    let blocks = std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut heard = 0_u64;
            while !done.load(Ordering::Relaxed) {
                // What is heard now moves on, as the device's clock does.
                let _ = (showing.at(heard), showing.latest(), showing.sent());
                heard += 97;
                asked.fetch_add(1, Ordering::Relaxed);
            }
        });
        let _over = Over(&done);
        architect::rt::assert_no_alloc(|| {
            let mut block = Block::new(0, 512, SampleRate::constant(48_000));
            let mut blocks = 0_u64;
            while blocks < 20_000 || (asked.load(Ordering::Relaxed) < 20_000 && blocks < 400_000) {
                rig.clear_inputs(512);
                let frames = rig.input::<Video>(0).expect("a video input");
                // One to three frames a block, so the ring turns over many times.
                for k in 0..=(blocks % 3) as u32 {
                    frames.push(FrameEvent {
                        offset: 100 * k,
                        frame: FrameHandle((blocks as u32).wrapping_mul(3).wrapping_add(k)),
                    });
                }
                rig.run(&mut outlet, &block);
                block = block.next();
                blocks += 1;
            }
            blocks
        })
    });
    assert!(showing.sent() >= blocks, "{} frames kept over {blocks} blocks", showing.sent());
}
