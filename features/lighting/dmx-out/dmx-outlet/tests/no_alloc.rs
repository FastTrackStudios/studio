//! `process` never allocates or frees, counted on the thread that runs it,
//! while events arrive on every universe it holds and the control side
//! reads what it publishes.

use dmx::{Dmx, DmxEvent};
use dmx_outlet::DmxOutlet;
use processor::{Format, Rig};
use time::{Block, SampleRate};

architect::rt::count_allocations!();

#[test]
fn processing_allocates_nothing() {
    let (controller, mut processor) = DmxOutlet::pair();
    let mut rig = Rig::new(
        &processor,
        &Format {
            max_frames: 256,
            channels: 1,
            events: 64,
        },
    );
    let applied = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, 256, SampleRate::constant(48_000));
        for n in 0..20_000_u32 {
            rig.clear_inputs(256);
            let input = rig.input::<Dmx>(0).unwrap();
            for i in 0..16_u32 {
                input.push(DmxEvent {
                    offset: i,
                    universe: 1 + ((n + i) % 8) as u16,
                    channel: ((n * 7 + i) % 512) as u16,
                    level: (n % 256) as u8,
                });
            }
            rig.run(&mut processor, &block);
            block = block.next();
        }
        processor.lights()
    });
    assert!(applied.numbers.iter().all(|n| *n != 0), "every slot in use");
    assert_eq!(controller.dropped(), 0);
}
