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

/// The grand master goes on over a frozen stage, and a fixture under test is
/// over both.
#[test]
fn the_grand_master_dims_a_frozen_stage() {
    let (source, _processor) = showing(&[10, 20, 30, 40]);
    source.freeze(vec![(1, 0, 200), (1, 1, 100)]);
    source.hold(vec![(1, 2, 255)], Vec::new());
    let first = |source: &Source| source.lights().unwrap().universe(1).unwrap()[..4].to_vec();
    assert_eq!(first(&source), [200, 100, 255, 40]);
    source.set_master(0.5, vec![(1, 0)]);
    assert_eq!(first(&source), [100, 100, 255, 40]);
    source.set_master(0.0, vec![(1, 0)]);
    assert_eq!(first(&source), [0, 100, 255, 40]);
    assert_eq!(source.published().unwrap().universe(1).unwrap()[..4], [10, 20, 30, 40]);
    source.freeze(Vec::new());
    source.set_master(1.0, vec![(1, 0)]);
    assert_eq!(first(&source), [10, 20, 255, 40]);
}

/// A panic is on till it's cleared: the next song's own rules don't end it,
/// nor bring one back that was cleared since.
#[test]
fn the_next_song_leaves_a_panic_as_it_is() {
    let (source, _processor) = showing(&[10]);
    source.set_safety(true, true);
    source.song_coming(true);
    source.set_safety(false, true);
    assert!(source.panicked(), "on in the next song too");
    source.set_safety(false, true);
    assert!(!source.panicked(), "cleared there");
    source.song_coming(true);
    source.set_safety(true, true);
    assert!(!source.panicked(), "and not back with the song before");
    source.song_coming(true);
    source.song_coming(false);
    source.set_safety(true, true);
    assert!(source.panicked(), "a song that didn't open keeps nothing");
}

/// Blind again part of the way back from it parks what the room has then.
#[test]
fn blind_again_on_the_way_back_parks_what_the_room_has() {
    let level = |byte: u8| {
        let mut lights = Lights::default();
        lights.hold(&[(1, 0, byte)]);
        lights
    };
    let first = |lights: Option<Lights>| lights.unwrap().universe(1).unwrap()[0];
    let (target, source) = (crate::Target::default(), Source::default());
    target.blind(Some(level(200)));
    assert_eq!(first(target.kept(&source, Some(level(0)), 10.0)), 200);
    target.blind(None);
    assert_eq!(first(target.kept(&source, Some(level(0)), 11.0)), 200);
    let part = first(target.kept(&source, Some(level(0)), 11.25));
    assert_eq!(part, 100);
    target.blind(target.going_out(Some(level(0))));
    assert_eq!(first(target.kept(&source, Some(level(0)), 11.3)), 100);
}

/// A universe only the last rig had is sent dark, its heads left where they
/// were: a node keeps the last frame it's sent. Back in the rig it's the
/// show's again.
#[test]
fn a_universe_the_next_rig_hasnt_goes_dark() {
    let (source, _processor) = showing(&[200, 90]);
    source.set_universes(vec![1]);
    source.set_dark(vec![(1, 0, 0)]);
    let (next, _next_processor) = DmxOutlet::pair();
    source.set_universes(vec![2]);
    source.set_dark(vec![(2, 0, 0)]);
    let dark = |source: &Source| source.lights().unwrap().universe(1).unwrap()[..2].to_vec();
    assert_eq!(dark(&source), [200, 90], "the show's till the song lands");
    source.landed();
    assert_eq!(dark(&source), [0, 90], "whatever the outlet has kept of it");
    source.set(Some(next));
    source.set_universes(vec![2, 3]);
    assert_eq!(dark(&source), [0, 90], "and at the song after");
    source.set_universes(vec![1]);
    assert!(source.lights().unwrap().universe(1).is_none(), "the show's to send");
}

/// A song with no lights on its way: the one playing keeps its own till it
/// lands.
#[test]
fn an_outlet_leaving_is_read_till_the_song_lands() {
    let (source, _processor) = showing(&[200]);
    source.set_dark(vec![(1, 0, 0)]);
    let first = || source.lights().unwrap().universe(1).unwrap()[0];
    source.leave();
    assert_eq!(first(), 200);
    source.landed();
    assert_eq!(first(), 0);
    source.landed();
    let (next, _next_processor) = DmxOutlet::pair();
    source.set(Some(next));
    source.leave();
    let (again, _again_processor) = DmxOutlet::pair();
    source.set(Some(again));
    source.landed();
    assert!(source.0.read().unwrap().current.is_some(), "one made since stays");
}

/// Two songs gone to before the first lands: the one playing still goes dark.
#[test]
fn a_song_passed_over_leaves_the_playing_ones_universe_dark() {
    let playing = || {
        let (source, processor) = showing(&[200, 90]);
        source.set_universes(vec![1]);
        source.set_dark(vec![(1, 0, 0)]);
        (source, processor)
    };
    let sent = |source: &Source| source.lights().unwrap().universe(1).unwrap()[..2].to_vec();
    let (source, _processor) = playing();
    source.set_universes(vec![2]);
    source.set_dark(vec![(2, 0, 0)]);
    source.set_universes(vec![3]);
    source.set_dark(vec![(3, 0, 0)]);
    source.landed();
    assert_eq!(sent(&source), [0, 90], "past a lit one");

    let (source, _processor) = playing();
    source.leave();
    let (next, _next_processor) = DmxOutlet::pair();
    source.set(Some(next));
    source.set_universes(vec![2]);
    source.landed();
    assert_eq!(sent(&source), [0, 90], "past one with no lights");
}

/// A song on its way on another rig: the grand master holds the lights of the
/// one playing down till it lands, then the next one's.
#[test]
fn the_grand_master_stays_on_the_song_playing_till_the_next_lands() {
    let source = Source::default();
    source.set_intensities(vec![(1, 0)]);
    source.set_level(0.5);
    let scaled = |source: &Source| {
        let mut lights = Lights::default();
        lights.hold(&[(1, 0, 200), (1, 1, 200)]);
        let held = source.1.read().unwrap();
        lights.scale(&held.intensities, held.master);
        let levels = lights.universe(1).unwrap();
        [levels[0], levels[1]]
    };
    source.arriving();
    source.set_intensities(vec![(1, 1)]);
    source.set_level(0.25);
    assert_eq!(scaled(&source), [50, 200], "the song playing");
    source.landed();
    assert_eq!(scaled(&source), [200, 50], "the next one");
}

/// A rig patched another way mid-song, dimmed: nobody knows to the frame when
/// its first frame goes out, so both places are dimmed till it has.
#[test]
fn a_repatched_rig_stays_dimmed_in_both_places_till_it_lands() {
    let source = Source::default();
    source.set_intensities(vec![(1, 0)]);
    source.set_level(0.5);
    let scaled = |source: &Source| {
        let mut lights = Lights::default();
        lights.hold(&[(1, 0, 200), (1, 1, 200)]);
        let held = source.1.read().unwrap();
        lights.scale(&held.intensities, held.master);
        let levels = lights.universe(1).unwrap();
        [levels[0], levels[1]]
    };
    source.repatching();
    source.set_intensities(vec![(1, 1)]);
    assert_eq!(scaled(&source), [100, 100], "either may be going out");
    source.landed();
    assert_eq!(scaled(&source), [200, 100], "the new rig");
    source.arriving();
    source.set_intensities(vec![(1, 0)]);
    assert_eq!(scaled(&source), [200, 100], "a song coming in waits for it");
}
