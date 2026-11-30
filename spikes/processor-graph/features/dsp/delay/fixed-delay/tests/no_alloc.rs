architect::rt::count_allocations!();

use audio::Audio;
use fixed_delay::FixedDelay;
use processor::{Format, Rig};
use time::{Block, SampleRate};

#[test]
fn processing_never_touches_the_allocator() {
    let format = Format { max_frames: 256, channels: 2, events: 0 };
    let mut delay = FixedDelay::new(1_000, &format);
    let mut rig = Rig::new(&delay, &format);
    rig.input::<Audio>(0).unwrap().channel_mut(1).fill(0.25);
    architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, 256, SampleRate(48_000));
        for _ in 0..20_000 {
            rig.run(&mut delay, &block);
            block = block.next();
        }
    });
}
