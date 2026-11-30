architect::rt::count_allocations!();

use audio::Audio;
use ducker::Ducker;
use processor::{Format, Rig};
use time::{Block, SampleRate};

#[test]
fn processing_never_touches_the_allocator() {
    let format = Format { max_frames: 256, channels: 2, events: 0 };
    let mut ducker = Ducker { threshold: 0.5, depth: 0.25 };
    let mut rig = Rig::new(&ducker, &format);
    rig.input::<Audio>(1).unwrap().channel_mut(0).fill(0.75);
    architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, 256, SampleRate(48_000));
        for _ in 0..20_000 {
            rig.run(&mut ducker, &block);
            block = block.next();
        }
    });
}
