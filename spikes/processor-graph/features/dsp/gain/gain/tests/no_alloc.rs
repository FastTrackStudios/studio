architect::rt::count_allocations!();

use audio::Audio;
use processor::{Format, Rig};
use time::{Block, SampleRate};

#[test]
fn processing_never_touches_the_allocator_while_the_level_changes() {
    let format = Format { max_frames: 256, channels: 2, events: 0 };
    let (controller, mut processor) = gain::gain(1.0);
    let mut rig = Rig::new(&processor, &format);
    rig.input::<Audio>(0).unwrap().channel_mut(0).fill(0.5);
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut level = 0.0;
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                controller.set_level(level);
                level = (level + 0.01) % 1.0;
            }
        });
        architect::rt::assert_no_alloc(|| {
            let mut block = Block::new(0, 256, SampleRate(48_000));
            for _ in 0..20_000 {
                rig.run(&mut processor, &block);
                block = block.next();
            }
        });
        done.store(true, std::sync::atomic::Ordering::Relaxed);
    });
}
