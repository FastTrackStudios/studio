//! A fixture under test: bytes held above every player, laid over what the
//! outlet publishes when the control side reads it (`Source::lights`), the
//! show's bytes beside them as they were, and gone when released.

use crate::{DmxOutlet, Lights, Source};
use dmx::{Dmx, DmxEvent};
use processor::{Format, Rig};
use time::{Block, SampleRate};

const FORMAT: Format = Format {
    max_frames: 480,
    channels: 1,
    events: 64,
};

/// An outlet that has published the show's `levels` on universe 1, from
/// channel 0, behind a source.
fn showing(levels: &[u8]) -> (Source, crate::DmxOutletProcessor) {
    let (controller, mut processor) = DmxOutlet::pair();
    let mut rig = Rig::new(&processor, &FORMAT);
    rig.clear_inputs(480);
    let dmx = rig.input::<Dmx>(0).unwrap();
    for (channel, level) in (0_u16..).zip(levels) {
        assert!(dmx.push(DmxEvent {
            offset: 0,
            universe: 1,
            channel,
            level: *level
        }));
    }
    rig.run(&mut processor, &Block::new(0, 480, SampleRate::constant(48_000)));
    let source = Source::default();
    source.set(Some(controller));
    (source, processor)
}

#[test]
fn held_bytes_are_above_the_shows_and_the_rest_is_the_shows() {
    let (source, _processor) = showing(&[10, 20, 30, 40]);
    source.hold(vec![(1, 1, 255), (1, 2, 0)], Vec::new());
    let lights = source.lights().expect("an outlet");
    assert_eq!(&lights.universe(1).unwrap()[..4], &[10, 255, 0, 40]);
}

#[test]
fn a_release_gives_the_channels_back_to_the_show() {
    let (source, _processor) = showing(&[10, 20, 30, 40]);
    source.hold(vec![(1, 1, 255)], Vec::new());
    source.hold(Vec::new(), Vec::new());
    assert_eq!(&source.lights().unwrap().universe(1).unwrap()[..4], &[10, 20, 30, 40]);
}

#[test]
fn a_held_universe_the_show_doesnt_send_goes_out_all_the_same() {
    let (source, _processor) = showing(&[10]);
    source.hold(vec![(3, 0, 99)], Vec::new());
    assert_eq!(source.lights().unwrap().universe(3).unwrap()[0], 99);
    let none = Source::default();
    assert!(none.lights().is_none(), "nothing held, no outlet: no lights");
    none.hold(vec![(2, 511, 7)], Vec::new());
    assert_eq!(none.lights().unwrap().universe(2).unwrap()[511], 7);
}

#[test]
fn a_channel_past_the_universe_is_left_out() {
    let mut lights = Lights::default();
    lights.hold(&[(1, 512, 9), (0, 0, 9)]);
    assert!(lights.universe(1).is_some_and(|u| u.iter().all(|b| *b == 0)));
}

#[test]
fn panic_lets_nothing_held_through_and_strobes_off_closes_its_strobe() {
    let (source, _processor) = showing(&[10, 20, 30, 40]);
    source.hold(vec![(1, 1, 255), (1, 3, 200)], vec![(1, 3, 0)]);
    source.set_safety(false, false);
    assert_eq!(
        &source.lights().unwrap().universe(1).unwrap()[..4],
        &[10, 255, 30, 0],
        "strobes off: its strobe closed"
    );
    source.set_safety(true, true);
    assert_eq!(
        &source.lights().unwrap().universe(1).unwrap()[..4],
        &[10, 20, 30, 40],
        "panic: the show's frame alone"
    );
    source.set_safety(false, true);
    assert_eq!(&source.lights().unwrap().universe(1).unwrap()[..4], &[10, 255, 30, 200]);
}
