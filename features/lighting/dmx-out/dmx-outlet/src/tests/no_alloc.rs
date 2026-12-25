//! `process` never allocates or frees, counted on the thread that runs it,
//! while events arrive on every universe it holds and the control side
//! reads what it publishes.

use crate::DmxOutlet;
use dmx::{Dmx, DmxEvent};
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

/// The on-stop's dimming too (#1159): the transport stopping and playing
/// every few blocks under a fade to black, events arriving all the while.
#[test]
fn dimming_on_a_stop_allocates_nothing() {
    use transport::{Timeline, TimelineEvent};
    let (controller, mut processor) = DmxOutlet::pair();
    controller.set_on_stop(light_safety::OnStop::FadeToBlack { seconds: 0.5 });
    let mut rig = Rig::new(
        &processor,
        &Format {
            max_frames: 256,
            channels: 1,
            events: 64,
        },
    );
    let dimmed = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, 256, SampleRate::constant(48_000));
        let mut least = u8::MAX;
        for n in 0..20_000_u32 {
            rig.clear_inputs(256);
            let playing = (n / 50) % 2 == 0;
            rig.input::<Timeline>(1).unwrap().push(TimelineEvent {
                offset: 0,
                position: time::Samples(i64::from(n) * 256),
                playing,
                bpm: 120.0,
                quarters_past: 0.0,
                metronome: false,
                rate: 1.0,
                fraction: 0.0,
                looping: Default::default(),
                meter: Default::default(),
            });
            rig.input::<Dmx>(0).unwrap().push(DmxEvent {
                offset: 0,
                universe: 1 + (n % 8) as u16,
                channel: 0,
                level: 255,
            });
            rig.run(&mut processor, &block);
            least = least.min(processor.lights().universe(1).map_or(255, |u| u[0]));
            block = block.next();
        }
        least
    });
    assert!(dimmed < 255, "the dimming ran: {dimmed}");
}
