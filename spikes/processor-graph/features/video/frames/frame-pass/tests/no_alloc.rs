architect::rt::count_allocations!();

use frame_pass::FramePass;
use processor::{Format, Rig};
use time::{Block, SampleRate};
use video::{FrameEvent, FrameHandle, Video};

#[test]
fn processing_never_touches_the_allocator() {
    let format = Format { max_frames: 256, channels: 0, events: 16 };
    let mut pass = FramePass::new(2_000, &format);
    let mut rig = Rig::new(&pass, &format);
    architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, 256, SampleRate(48_000));
        for n in 0..20_000u32 {
            if let Some(frames) = rig.input::<Video>(0) {
                frames.clear();
                frames.push(FrameEvent { offset: n % 256, frame: FrameHandle(n) });
            }
            rig.run(&mut pass, &block);
            block = block.next();
        }
    });
}
