//! What the rig does when the transport stops (the safety rules' on-stop,
//! #1159), by hand: the outlet given the transport's timeline and a level,
//! a block at a time. Hold keeps the frame sent before the stop, whatever
//! the show sends after; Black is zero from the block that stops; FadeToBlack brings the frame on the wire at the stop down
//! over its seconds of blocks; play again and the show's frame is back on
//! that block. Where a head points stays as it was. What it publishes is what every output sends, whatever its
//! kind.

use crate::{DmxOutlet, DmxOutletProcessor, Source};
use dmx::{Dmx, DmxEvent};
use light_safety::OnStop;
use processor::{Format, Rig};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

const FORMAT: Format = Format {
    max_frames: 480,
    channels: 1,
    events: 64,
};
/// 480 frames at 48 kHz: a block is 10 ms.
const FRAMES: u32 = 480;

struct Outlet {
    controller: crate::DmxOutletController,
    processor: DmxOutletProcessor,
    rig: Rig,
    block: Block,
}

impl Outlet {
    fn new(on_stop: OnStop) -> Outlet {
        let (controller, processor) = DmxOutlet::pair();
        controller.set_on_stop(on_stop);
        let rig = Rig::new(&processor, &FORMAT);
        Outlet {
            controller,
            processor,
            rig,
            block: Block::new(0, FRAMES, SampleRate::constant(48_000)),
        }
    }

    /// One block, the transport `playing` or not, with `level` on universe
    /// 1's first channel if given. Universe 1's first channel as published.
    fn block(&mut self, playing: bool, level: Option<u8>) -> u8 {
        match level {
            Some(level) => self.block_with(playing, &[(0, level)]),
            None => self.block_with(playing, &[]),
        }
    }

    /// Universe 1's first three channels as published.
    fn sent(&self) -> [u8; 3] {
        self.processor.lights().universe(1).unwrap()[..3].try_into().unwrap()
    }

    /// [`Outlet::block`] with these levels on universe 1's channels.
    fn block_with(&mut self, playing: bool, levels: &[(u16, u8)]) -> u8 {
        self.rig.clear_inputs(FRAMES);
        let timeline = self.rig.input::<Timeline>(1).expect("the outlet follows the timeline");
        assert!(timeline.push(TimelineEvent {
            offset: 0,
            position: Samples(i64::try_from(self.block.start).unwrap()),
            playing,
            bpm: 120.0,
            metronome: false,
            rate: 1.0,
            fraction: 0.0,
            looping: Default::default(),
            meter: Default::default(),
        }));
        for (channel, level) in levels.iter().copied() {
            let dmx = self.rig.input::<Dmx>(0).unwrap();
            assert!(dmx.push(DmxEvent {
                offset: 0,
                universe: 1,
                channel,
                level
            }));
        }
        self.rig.run(&mut self.processor, &self.block);
        self.block = self.block.next();
        self.processor.lights().universe(1).map_or(0, |u| u[0])
    }

    /// `blocks` blocks stopped, the last one's level.
    fn stopped_for(&mut self, blocks: u32) -> u8 {
        (0..blocks).map(|_| self.block(false, None)).last().unwrap_or(0)
    }
}

#[test]
fn hold_keeps_the_last_frame_on_the_wire_whatever_the_show_sends_after() {
    let mut outlet = Outlet::new(OnStop::Hold);
    assert_eq!(outlet.block(true, Some(200)), 200);
    // The stop returns the playhead to a dark start: the player sends it on
    // the stop's block, and later.
    assert_eq!(outlet.block(false, Some(0)), 200, "the frame sent before the stop stays");
    assert_eq!(outlet.stopped_for(300), 200, "three seconds stopped, still held");
    assert_eq!(
        outlet.block(false, Some(90)),
        200,
        "what the show sends while stopped waits for play"
    );
    assert_eq!(outlet.block(true, None), 90, "play: the show from the playhead");
}

#[test]
fn a_fade_brings_down_the_frame_the_wire_had_at_the_stop() {
    // A stop that returns the playhead to a dark start: the player sends
    // its dark frame on the stop's block; the fade is of what was lit.
    let mut outlet = Outlet::new(OnStop::FadeToBlack { seconds: 1.0 });
    assert_eq!(outlet.block(true, Some(200)), 200);
    let first = outlet.block(false, Some(0));
    assert!(first >= 198, "the lit frame, starting down: {first}");
    let half = outlet.stopped_for(49);
    assert!((95..=105).contains(&half), "{half}");
    assert_eq!(outlet.block(true, None), 0, "play again: the show's own frame, dark at the start");
}

#[test]
fn black_is_zero_from_the_block_that_stops_and_play_brings_the_show_back() {
    let mut outlet = Outlet::new(OnStop::Black);
    assert_eq!(outlet.block(true, Some(200)), 200);
    assert_eq!(outlet.block(false, None), 0, "black on the stop's block");
    assert_eq!(outlet.stopped_for(100), 0);
    assert_eq!(outlet.block(true, None), 200, "play again: the show's frame on that block");
    assert!(
        outlet
            .controller
            .wait_for_lights(outlet.processor.lights(), std::time::Duration::from_secs(5)),
        "the control side reads it"
    );
}

#[test]
fn fade_to_black_comes_down_over_its_seconds() {
    let mut outlet = Outlet::new(OnStop::FadeToBlack { seconds: 1.0 });
    assert_eq!(outlet.block(true, Some(200)), 200);
    let first = outlet.block(false, None);
    assert!(first >= 198, "it starts from the show's level: {first}");
    let half = outlet.stopped_for(49); // 0.5 s after the stop
    assert!((95..=105).contains(&half), "about half after half a second: {half}");
    let end = outlet.stopped_for(51); // 1.0 s
    assert_eq!(end, 0, "black after its second");
    assert_eq!(outlet.stopped_for(10), 0);
    assert_eq!(outlet.block(true, None), 200);
}

/// A head at the front of the room: its pan (channel 1, and 70, past the
/// mask's first word) isn't light, its dimmer (channel 0) is.
#[test]
fn a_stop_dims_the_light_and_leaves_heads_where_they_point() {
    for (on_stop, blocks) in [(OnStop::Black, 1), (OnStop::FadeToBlack { seconds: 1.0 }, 101)] {
        let mut outlet = Outlet::new(on_stop);
        outlet
            .controller
            .set_steady(crate::Steady::new([(1, 1), (1, 70), (1, 900), (0, 3)]));
        outlet.rig.clear_inputs(FRAMES);
        let dmx = outlet.rig.input::<Dmx>(0).unwrap();
        for (channel, level) in [(1, 180), (70, 90), (2, 60)] {
            assert!(dmx.push(DmxEvent {
                offset: 0,
                universe: 1,
                channel,
                level
            }));
        }
        outlet.rig.run(&mut outlet.processor, &outlet.block);
        outlet.block = outlet.block.next();
        assert_eq!(outlet.block(true, Some(200)), 200);
        for n in 0..blocks {
            outlet.block(false, None);
            let lights = outlet.processor.lights();
            let sent = lights.universe(1).unwrap();
            assert_eq!((sent[1], sent[70]), (180, 90), "{on_stop:?}, block {n}");
        }
        let lights = outlet.processor.lights();
        let sent = lights.universe(1).unwrap();
        assert_eq!((sent[0], sent[2]), (0, 0), "{on_stop:?}: dark");
    }
}

/// Universe 1's second and third channels after a stop with nothing kept
/// steady: down with the rest, as every show without `on_stop_keeps_heads` is.
#[test]
fn with_nothing_steady_every_channel_goes_down() {
    let mut outlet = Outlet::new(OnStop::FadeToBlack { seconds: 1.0 });
    outlet.block_with(true, &[(0, 200), (1, 180), (2, 60)]);
    outlet.stopped_for(51); // 0.5 s after the stop
    let half = |level: u8| (f32::from(level) * 0.5) as u8;
    assert_eq!(outlet.sent(), [half(200), half(180), half(60)]);
    outlet.stopped_for(60);
    assert_eq!(outlet.sent(), [0; 3]);
}

/// A rig patched again during a fade: the frame going down is the old rig's,
/// so what was steady in it stays so, and the new rig's isn't held in it.
#[test]
fn a_repatch_during_a_fade_waits_for_the_next_stop() {
    let mut outlet = Outlet::new(OnStop::FadeToBlack { seconds: 1.0 });
    outlet.controller.set_steady(crate::Steady::new([(1, 1)]));
    outlet.block_with(true, &[(0, 200), (1, 180), (2, 60)]);
    outlet.stopped_for(10);
    outlet.controller.set_steady(crate::Steady::new([(1, 0), (1, 2)]));
    outlet.stopped_for(100);
    assert_eq!(outlet.sent(), [0, 180, 0], "the light out, the head where it was");
    outlet.block_with(true, &[]);
    outlet.stopped_for(110);
    assert_eq!(outlet.sent(), [200, 0, 60], "the next stop: the new rig's");
}

#[test]
fn an_engine_that_never_played_shows_its_lights_as_they_are() {
    // A cue taken by hand before anything played: there was no stop.
    let mut outlet = Outlet::new(OnStop::Black);
    assert_eq!(outlet.block(false, Some(150)), 150);
    assert_eq!(outlet.stopped_for(10), 150);
}

#[test]
fn the_rule_changed_while_stopped_takes_effect_on_the_next_block() {
    let mut outlet = Outlet::new(OnStop::Hold);
    outlet.block(true, Some(200));
    assert_eq!(outlet.block(false, None), 200);
    outlet.controller.set_on_stop(OnStop::Black);
    assert_eq!(outlet.block(false, None), 0, "black from the next block");
    outlet.controller.set_on_stop(OnStop::Hold);
    assert_eq!(outlet.block(false, None), 200, "held again: the frame at the stop");
}

/// A lit fixture given another address while stopped: dark at the old one, lit
/// at the new, and what the show sends long after waits for play as before.
#[test]
fn a_patch_while_stopped_moves_the_frame_held() {
    let mut outlet = Outlet::new(OnStop::Hold);
    outlet.block(true, Some(200));
    assert_eq!(outlet.stopped_for(10), 200);
    outlet.controller.set_repatched(1);
    assert_eq!(outlet.block(false, None), 200, "till the show is built for it");
    outlet.block_with(false, &[(0, 0), (2, 200)]);
    assert_eq!(outlet.sent(), [0, 0, 200]);
    outlet.stopped_for(400);
    outlet.block_with(false, &[(2, 10)]);
    assert_eq!(outlet.sent(), [0, 0, 200], "held");
    // Played on, patched while it plays, stopped: held as ever.
    outlet.block(true, Some(50));
    outlet.controller.set_repatched(2);
    outlet.block(true, None);
    assert_eq!(outlet.block(false, Some(0)), 50);
}

#[test]
fn an_outlet_with_no_timeline_holds() {
    // Not connected to a transport (a graph with no lighting player has
    // none): nothing stops, so the frame is as it is.
    let (_controller, mut processor) = DmxOutlet::pair();
    processor_runs_without_a_timeline(&mut processor);
}

fn processor_runs_without_a_timeline(processor: &mut DmxOutletProcessor) {
    let mut rig = Rig::new(processor, &FORMAT);
    assert!(rig.input::<Dmx>(0).unwrap().push(DmxEvent {
        offset: 0,
        universe: 1,
        channel: 0,
        level: 9
    }));
    rig.run(processor, &Block::new(0, FRAMES, SampleRate::constant(48_000)));
    assert_eq!(processor.lights().universe(1).unwrap()[0], 9);
}

/// An outlet whose show played at 200 and was stopped: its playhead back at a
/// start where the show sends 90.
fn stopped(on_stop: OnStop, before: impl Fn(&Source)) -> (Outlet, Source) {
    let mut outlet = Outlet::new(on_stop);
    let source = Source::default();
    source.set_on_stop(on_stop);
    source.set(Some(outlet.controller.clone()));
    outlet.block(true, Some(200));
    before(&source);
    outlet.block(true, None);
    outlet.block(false, Some(90));
    outlet.block(false, None);
    (outlet, source)
}

/// What the rule leaves lit of the 200.
fn left(on_stop: OnStop) -> u8 {
    if on_stop == OnStop::Hold { 200 } else { 0 }
}

#[test]
fn a_black_out_after_a_stop_is_dark_and_lets_go_as_it_was() {
    for on_stop in [OnStop::Hold, OnStop::Black] {
        let (mut outlet, source) = stopped(on_stop, |_| {});
        for _ in 0..2 {
            source.set_hands(true, 0);
            // The players' dark comes a block later: never the 90 between.
            assert_eq!(outlet.block(false, None), left(on_stop));
            assert_eq!(outlet.block(false, Some(0)), 0, "dark, the transport stopped");
            assert_eq!(outlet.stopped_for(50), 0);
            source.set_hands(false, 0);
            assert_eq!(outlet.block(false, Some(90)), left(on_stop), "let go: as the stop left it");
        }
        assert_eq!(outlet.block(true, Some(120)), 120, "play: the show");
        assert_eq!(
            outlet.block(false, Some(30)),
            if on_stop == OnStop::Hold { 120 } else { 0 },
            "the next stop"
        );
    }
}

/// The players already send dark (the start is): nothing new comes from them.
#[test]
fn a_black_out_with_nothing_new_to_send_is_dark_within_a_quarter_second() {
    let mut outlet = Outlet::new(OnStop::Hold);
    outlet.block(true, Some(200));
    outlet.block(false, Some(0));
    outlet.controller.set_hands(crate::Hands {
        over: true,
        ..crate::Hands::default()
    });
    assert_eq!(outlet.stopped_for(26), 0);
}

/// What `source` gives the wire on the first channel.
fn wire(source: &Source) -> u8 {
    source.lights().unwrap().universe(1).unwrap()[0]
}

/// Dark on the next frame read, with no block run and nothing from the
/// players, never lit on the way, and back at once.
#[test]
fn a_panic_is_dark_at_once_playing_or_stopped() {
    for on_stop in [OnStop::Hold, OnStop::Black] {
        let (mut outlet, source) = stopped(on_stop, |_| {});
        source.set_dark(vec![(1, 0, 0), (2, 0, 0)]);
        source.set_safety(true, true);
        assert_eq!(wire(&source), 0, "stopped");
        assert!(source.lights().unwrap().universe(2).is_none(), "no universe the show doesn't send");
        outlet.block(false, Some(90));
        assert_eq!(wire(&source), 0);
        source.set_safety(false, true);
        assert_eq!(wire(&source), left(on_stop), "as the stop left it");

        outlet.block(true, Some(120));
        assert_eq!(wire(&source), 120);
        source.set_safety(true, true);
        assert_eq!(wire(&source), 0, "playing");

        // Stopped in the panic, the players dark, then cleared.
        outlet.block(true, Some(0));
        outlet.block(false, None);
        source.set_safety(false, true);
        outlet.block(false, Some(90));
        assert_eq!(wire(&source), if on_stop == OnStop::Hold { 90 } else { 0 });
    }
}

#[test]
fn a_look_pressed_after_a_stop_is_lit_and_one_from_before_it_is_not_news() {
    for on_stop in [OnStop::Hold, OnStop::Black] {
        let (mut outlet, source) = stopped(on_stop, |source| source.set_hands(false, 7));
        assert_eq!(outlet.block(false, None), left(on_stop), "pressed in the song: the rule holds");
        source.set_hands(false, 8);
        assert_eq!(outlet.block(false, Some(60)), 60);
        assert_eq!(outlet.block(false, Some(70)), 70, "and goes on being lit");
        source.set_hands(false, 7);
        assert_eq!(outlet.block(false, Some(90)), left(on_stop));
    }
}

/// Black out in the song, the song stopped under it, then let go.
#[test]
fn a_black_out_a_stop_was_made_under_lets_go_under_hold_and_stays_dark_under_black() {
    for on_stop in [OnStop::Hold, OnStop::Black] {
        let (mut outlet, source) = stopped(on_stop, |source| source.set_hands(true, 0));
        source.set_hands(false, 0);
        assert_eq!(outlet.block(false, Some(90)), if on_stop == OnStop::Hold { 90 } else { 0 });
    }
}

/// The room parked on a lit frame: a black out goes through, another hold
/// over the show doesn't, and let go, the parked frame is back.
#[test]
fn a_black_out_goes_out_while_the_wire_is_parked() {
    let (mut outlet, source) = stopped(OnStop::Hold, |_| {});
    source.set_dark(vec![(1, 0, 0)]);
    let target = crate::Target::default();
    target.blind(source.lights());
    let sent = |at: f64| target.kept(&source, source.lights(), at).unwrap().universe(1).unwrap()[0];
    source.set_hands(true, 0);
    outlet.block(false, Some(70));
    assert_eq!(sent(1.0), 200, "a walk-in is parked");
    outlet.block(false, Some(0));
    assert_eq!(sent(2.0), 0);
    source.set_hands(false, 0);
    outlet.block(false, Some(90));
    assert_eq!(sent(3.0), 200);
}

/// A seek that pre-rolls stops the transport to play on in a moment: no
/// on-stop for it; a stop pressed meanwhile is one, from there.
#[test]
fn a_seeks_pre_roll_isnt_a_stop() {
    for on_stop in [OnStop::Black, OnStop::FadeToBlack { seconds: 1.0 }] {
        let mut outlet = Outlet::new(on_stop);
        assert_eq!(outlet.block(true, Some(200)), 200);
        outlet.controller.set_moving(1);
        assert_eq!(outlet.stopped_for(15), 200, "held while it moves");
        assert_eq!(outlet.block(true, Some(120)), 120, "and on at the new place");
        assert_eq!(outlet.block(true, None), 120);
        let _ = outlet.stopped_for(1);
        assert_eq!(outlet.stopped_for(110), 0, "a stop once it plays on is a stop");
        assert_eq!(outlet.block(true, Some(120)), 120);
        outlet.controller.set_moving(2);
        assert_eq!(outlet.stopped_for(15), 120);
        outlet.controller.set_moving(0);
        let first = outlet.block(false, None);
        assert_eq!(outlet.stopped_for(110), 0, "a stop during a move goes dark");
        if on_stop != OnStop::Black {
            assert!(first > 100, "fading from its beginning: {first}");
        }
    }
}
