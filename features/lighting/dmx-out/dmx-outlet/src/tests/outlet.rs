//! The outlet by hand: DMX events in, the universes they leave published,
//! and offered to the output service (the in-memory fake), where each
//! universe with an output goes out by its limiter.

use std::time::Duration;

use crate::{DmxOutlet, Lights, Source, Target, forward_once, next_due, period, stamp};
use dmx::{Dmx, DmxEvent};
use dmx_out::{DmxOut, DmxOutRef, Output, OutputAction, OutputKind, Sacn};
use dmx_out_fake::InstantDmxOut;
use processor::{Format, Rig};
use time::{Block, SampleRate};

const FORMAT: Format = Format {
    max_frames: 64,
    channels: 1,
    events: 64,
};

fn set(universe: u16, channel: u16, level: u8) -> DmxEvent {
    DmxEvent {
        offset: 0,
        universe,
        channel,
        level,
    }
}

#[test]
fn events_become_universes_and_reach_the_output_that_patches_them() {
    let (controller, mut processor) = DmxOutlet::pair();
    let mut rig = Rig::new(&processor, &FORMAT);
    let input = rig.input::<Dmx>(0).unwrap();
    for event in [set(1, 0, 255), set(1, 1, 128), set(2, 511, 7), set(1, 0, 200)] {
        assert!(input.push(event));
    }
    rig.run(&mut processor, &Block::new(0, 64, SampleRate::constant(48_000)));
    let lights: Lights = processor.lights();
    assert_eq!(lights.universe(1).unwrap()[..2], [200, 128], "the latest on a channel stays");
    assert_eq!(lights.universe(2).unwrap()[511], 7);
    assert!(
        controller.wait_for_lights(lights, Duration::from_secs(5)),
        "the control side has them"
    );

    // Universe 1 patched to an sACN output; universe 2 to none.
    let out: DmxOutRef = std::sync::Arc::new(InstantDmxOut::new());
    out.execute(OutputAction::AddOutput {
        output: Output::new(1, OutputKind::Sacn(Sacn::default())),
    })
    .unwrap();
    let (source, target) = (Source::default(), Target::default());
    source.set(Some(controller));
    forward_once(&source, &target, 0.0);
    assert_eq!(out.last_sent(1), None, "no target, nothing sent");
    target.set(Some(out.clone()));
    forward_once(&source, &target, 0.1);
    assert_eq!(out.last_sent(1).unwrap()[..2], [200, 128]);
    assert_eq!(out.last_sent(2), None, "a universe with no output isn't sent");
}

#[test]
fn a_universe_past_the_ninth_is_dropped_and_counted() {
    let (controller, mut processor) = DmxOutlet::pair();
    let mut rig = Rig::new(&processor, &FORMAT);
    let input = rig.input::<Dmx>(0).unwrap();
    for universe in 1..=9 {
        assert!(input.push(set(universe, 0, 1)));
    }
    rig.run(&mut processor, &Block::new(0, 64, SampleRate::constant(48_000)));
    assert!(processor.lights().universe(9).is_none());
    assert_eq!(controller.dropped(), 1);
}

/// The forwarding's deadlines, the thread waking up to 4 ms late each time
/// (as it does): ten seconds of a frame changing every offer go out 40
/// times a second through an output at its most (`max_hz` 40), none held
/// back by the limiter. Stamped with when it woke, or sleeping a period
/// after each offer, a frame in every few never reached the wire.
#[test]
fn forwarding_on_deadlines_sends_every_changed_frame_at_the_rate() {
    let period = period(40.0);
    let mut limiter = dmx_out::Limiter::new(40.0, 1.0);
    let (mut due, mut sent) = (0.0, 0);
    for offer in 0..400_u32 {
        let late = f64::from(offer * 7 % 5) * 0.001;
        let now = due + late;
        let mut levels = [0; 512];
        levels[0] = u8::try_from(offer % 256).unwrap();
        levels[1] = u8::try_from(offer / 256).unwrap();
        sent += u32::from(limiter.should_send(&levels, due));
        due = next_due(due, now, period);
    }
    assert_eq!(sent, 400, "every changed frame goes out");
    assert!((due - 10.0).abs() < 1e-3, "40 offers a second: {due}");
    // Held up past a period, it starts again from now.
    assert!((next_due(1.0, 1.2, period) - 1.2).abs() < 1e-12);
    // What it offers then goes out then, for the strobe ceiling's count; a
    // little late, it keeps its deadline.
    assert_eq!((stamp(1.0, 1.2, period), stamp(1.0, 1.004, period)), (1.2, 1.0));
}
