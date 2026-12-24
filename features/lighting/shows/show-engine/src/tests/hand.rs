//! Hand playback over the timeline's show, by hand: GO, release, back,
//! pause and resume, the hand take on wall time and the timeline's on the
//! timeline, the old player's stack deciding who wins (the hand takes over
//! what it sets; the higher dimmer wins).

use super::common;

use crate::{CommandError, ShowControl};
use common::{Desk, RATE, Ticking, fixtures, state_at};
use dmx_encode::{PatchTable, VenueFixture};
use fixture::{Attribute, ColorChannel};
use light_show::{Cue, CueList, CueValue};
use show::{Bars, CueId, CueListId, Position};
use show_cook::Stage;
use show_player::PlayerCommand;
use tempo_map::{TempoMap, TimeSignature};

fn one_par() -> Stage {
    let record = VenueFixture {
        chan: Some(1),
        manufacturer: Some("Uking".into()),
        model: Some("Par".into()),
        universe: Some(1),
        address: Some(1),
        ..VenueFixture::default()
    };
    let table = PatchTable::from_venue(&[record], &fixtures());
    Stage {
        defaults: table.defaults(),
        table,
        ..Stage::default()
    }
}

fn cue(name: &str, at: Option<u32>, fade: f32, level: f32, red: f32, blue: f32) -> Cue {
    let value = |attr, value| CueValue { chan: 1, attr, value };
    Cue {
        name: name.into(),
        fade_secs: fade,
        values: vec![
            value(Attribute::Dimmer, level),
            value(
                Attribute::ColorAdd {
                    channel: ColorChannel::Red,
                },
                red,
            ),
            value(
                Attribute::ColorAdd {
                    channel: ColorChannel::Blue,
                },
                blue,
            ),
        ],
        at: at.map(|bar| Position::Absolute(Bars::bar(bar))),
        ..Cue::default()
    }
}

/// The timeline: red at 40 % from bar 1. For the hand (no place on the
/// timeline): cue 2 blue at full, cue 3 blue at 20 %, cue 4 blue fading up
/// over a second, cue 5 over two.
fn list() -> show::CueList {
    let list = CueList {
        cues: vec![
            cue("red", Some(1), 0.0, 0.4, 1.0, 0.0),
            cue("blue", None, 0.0, 1.0, 0.0, 1.0),
            cue("dim blue", None, 0.0, 0.2, 0.0, 1.0),
            cue("slow", None, 1.0, 1.0, 0.0, 1.0),
            cue("slower", None, 2.0, 1.0, 0.0, 1.0),
        ],
        ..CueList::default()
    };
    light_show::contract::list_to_contract(&list, CueListId(1), 1)
}

/// `(dimmer, red, blue)` on the wire now.
fn wire(desk: &Desk, stage: &Stage) -> (u8, u8, u8) {
    let fixture = stage.table.by_chan(1).unwrap();
    let now = state_at(&desk.sent, i64::MAX, &[1]);
    let at = |attr: Attribute| now.byte(1, 1 + fixture.map.offset_of(&attr).unwrap());
    (
        at(Attribute::Dimmer),
        at(Attribute::ColorAdd {
            channel: ColorChannel::Red,
        }),
        at(Attribute::ColorAdd {
            channel: ColorChannel::Blue,
        }),
    )
}

fn setup(playing: bool) -> (ShowControl, Desk) {
    let (controller, mut desk) = Desk::with(256, 64, Ticking::AfterEachBlock);
    let mut control = ShowControl::new(controller, RATE);
    control
        .follow(one_par(), &[list()], &TempoMap::constant(120.0, TimeSignature::COMMON), &[])
        .unwrap();
    control.command(PlayerCommand::Load { list: CueListId(1) }).unwrap();
    // A second in, playing; then, for a stopped desk, stopped there.
    desk.play_to(48_000);
    desk.playing = playing;
    desk.block();
    (control, desk)
}

/// Blocks for `seconds` of the engine's clock.
fn run(desk: &mut Desk, seconds: f64) {
    for _ in 0..(seconds * 48_000.0 / 256.0) as usize {
        desk.block();
    }
}

#[test]
fn a_go_over_a_running_timeline_show_then_released() {
    let stage = one_par();
    let (mut control, mut desk) = setup(true);
    assert_eq!(wire(&desk, &stage), (102, 255, 0), "the timeline: red at 40 %");
    // GO: the cue after the timeline's (blue at full) over it.
    control.command(PlayerCommand::Go).unwrap();
    run(&mut desk, 0.1);
    assert_eq!(
        wire(&desk, &stage),
        (255, 0, 255),
        "the hand takes the colour; the higher dimmer wins"
    );
    // GO again: blue at 20 %. The colour is the hand's; the dimmer the timeline's, higher.
    control.command(PlayerCommand::Go).unwrap();
    run(&mut desk, 0.3);
    assert_eq!(wire(&desk, &stage), (102, 0, 255));
    // Back: blue at full again.
    control.command(PlayerCommand::Back).unwrap();
    run(&mut desk, 0.3);
    assert_eq!(wire(&desk, &stage), (255, 0, 255));
    // Released: the timeline shows through from the next block.
    control.command(PlayerCommand::Release).unwrap();
    desk.settle();
    desk.block();
    assert_eq!(wire(&desk, &stage), (102, 255, 0), "the timeline again");
    assert_eq!(control.state().list, Some(CueListId(1)), "the list stays loaded");
}

#[test]
fn a_hand_fade_runs_on_wall_time_with_the_transport_stopped_and_pauses() {
    let stage = one_par();
    let (mut control, mut desk) = setup(false);
    let parked = desk.at;
    assert_eq!(wire(&desk, &stage).0, 102);
    control.command(PlayerCommand::GoTo { cue: CueId(4) }).unwrap();
    run(&mut desk, 0.5);
    let half = wire(&desk, &stage).0;
    assert!(
        (120..180).contains(&half),
        "half way up a one-second fade, the transport stopped: {half}"
    );
    run(&mut desk, 1.0);
    assert_eq!(wire(&desk, &stage).0, 255, "and up");
    assert_eq!(desk.at, parked, "the timeline never moved");

    // A two-second fade, paused part way: it holds; resumed, it finishes.
    control.command(PlayerCommand::GoTo { cue: CueId(5) }).unwrap();
    control.command(PlayerCommand::Release).unwrap();
    control.command(PlayerCommand::GoTo { cue: CueId(5) }).unwrap();
    // 1.2 s of 2: 60 %, above the timeline's 40 % (the higher dimmer wins).
    run(&mut desk, 1.2);
    control.command(PlayerCommand::Pause).unwrap();
    assert!(control.state().paused);
    run(&mut desk, 0.3);
    let held = wire(&desk, &stage).0;
    run(&mut desk, 1.0);
    assert_eq!(wire(&desk, &stage).0, held, "paused, the fade holds");
    assert!(held > 102 && held < 255, "part way: {held}");
    control.command(PlayerCommand::Resume).unwrap();
    run(&mut desk, 2.0);
    assert_eq!(wire(&desk, &stage).0, 255, "resumed, it finishes");
}

#[test]
fn hand_commands_need_a_list_and_a_take() {
    let (controller, _desk) = Desk::new(256, 64);
    let mut control = ShowControl::new(controller, RATE);
    assert_eq!(control.command(PlayerCommand::Go), Err(CommandError::NothingLoaded));
    control
        .follow(one_par(), &[list()], &TempoMap::constant(120.0, TimeSignature::COMMON), &[])
        .unwrap();
    control.command(PlayerCommand::Load { list: CueListId(1) }).unwrap();
    assert_eq!(control.command(PlayerCommand::Back), Err(CommandError::NoHandTake("back")));
    assert_eq!(control.command(PlayerCommand::Pause), Err(CommandError::NoHandTake("pause")));
    assert_eq!(
        control.command(PlayerCommand::GoTo { cue: CueId(9) }),
        Err(CommandError::NoSuchCue { cue: CueId(9) })
    );
}
