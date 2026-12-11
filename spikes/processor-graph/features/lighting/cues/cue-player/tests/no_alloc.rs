architect::rt::count_allocations!();

use cue_player::{Cue, Trigger, cue_player};
use processor::{Format, Rig};
use time::{Block, SampleRate};

#[test]
fn processing_never_touches_the_allocator_while_the_show_changes() {
    let format = Format { max_frames: 256, channels: 0, events: 64 };
    let (controller, mut player) = cue_player();
    let mut rig = Rig::new(&player, &format);
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut n = 0u64;
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                let cues: Vec<Cue> = (0..n % 50).map(|k| Cue { trigger: Trigger::At(k * 1_000), universe: 1, channel: k as u16, level: 255 }).collect();
                controller.follow(&cues);
                n += 1;
            }
        });
        architect::rt::assert_no_alloc(|| {
            let mut block = Block::new(0, 256, SampleRate(48_000));
            for _ in 0..20_000 {
                rig.run(&mut player, &block);
                block = Block::new(block.end() % 60_000, 256, block.rate);
            }
        });
        done.store(true, std::sync::atomic::Ordering::Relaxed);
    });
}
