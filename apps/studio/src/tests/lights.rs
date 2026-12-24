//! Golden's lights as the engine plays them, read the way the stage reads
//! them (the outlet's bytes through the patch): the heads in the palette's
//! Sky, the profile's chase moving the pars' level over the second half.

use crate::showcase::engine;
use project::Project as _;
use transport::{Transport as _, TransportAction};

/// The pars' and the heads' levels and colours at `seconds`, played from 0.
fn at(seconds: f64) -> stage_picture::StagePicture {
    at_after(seconds, |_| Vec::new())
}

/// The stage at `seconds` once `edit` (given golden) is done.
fn at_after(seconds: f64, edit: impl Fn(&project::ProjectState) -> Vec<project::ProjectAction>) -> stage_picture::StagePicture {
    let golden = view_fixtures::golden::golden().project;
    let engine = engine(&golden).expect("the engine opens golden");
    let actions = edit(&engine.project.state());
    if !actions.is_empty() {
        engine.project.execute_all(actions).expect("the edit is allowed");
    }
    engine.transport.execute(TransportAction::Play).unwrap();
    let mut rendered = Vec::new();
    let mut left = (seconds * 48_000.0) as u64;
    while left > 0 {
        let step = left.min(4_800);
        engine.render_into(step, &mut rendered).unwrap();
        left -= step;
    }
    let lights = engine.lights().expect("golden has lights");
    let project = engine.project.state();
    stage_picture::picture(&project.patch, &project.fixtures, |n| lights.universe(n))
}

#[test]
fn the_heads_are_the_palettes_sky_and_the_chase_moves_the_pars() {
    let early = at(3.0);
    let head = early.fixtures.iter().find(|f| f.name == "Spot 1").expect("a head");
    // Sky (0.45, 0.72, 1.0) as the engine solves it onto the heads' red,
    // green and blue: not the cue's white (255, 255, 230), and bluer than red.
    assert_ne!(head.colour, [255, 255, 230], "the palette's colour, over the cue's white");
    assert!(
        i32::from(head.colour[2]) - i32::from(head.colour[0]) > 40,
        "Sky is blue, not red: {:?}",
        head.colour
    );
    // The amber cue's chase (from beat 16 = 8 s): the pars' level moves
    // within a bar; the red before it holds still.
    let level = |picture: &stage_picture::StagePicture| picture.fixtures.iter().find(|f| f.name == "Par 1").map(|f| f.intensity).unwrap();
    let (red_a, red_b) = (level(&at(5.0)), level(&at(5.5)));
    assert!((red_a - red_b).abs() < 0.01, "no chase on the red: {red_a} {red_b}");
    let chased: Vec<f32> = [9.0, 9.25, 9.5, 9.75].iter().map(|s| level(&at(*s))).collect();
    let (low, high) = chased.iter().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    assert!(high - low > 0.2, "the chase moves the level: {chased:?}");
}

/// The cue editor's palette swatch, through the engine: Sky made red, the
/// heads go red; and its chase-faster button: the amber cue's chase twice
/// as fast, the pars on a different step at the same moments.
#[test]
fn a_palette_entry_and_a_chases_rate_change_what_the_engine_sends() {
    use lighting_item_view::model::{Change, SWATCHES, chase_rate, editor, palette};
    let item = |project: &project::ProjectState| view_fixtures::lighting::lights_item(project).expect("golden's lights");
    let actions_of = |project: &project::ProjectState, change: Change| -> Vec<project::ProjectAction> {
        match change {
            Change::Item(action) => action
                .to_item_actions(&project.items)
                .unwrap()
                .into_iter()
                .map(Into::into)
                .collect(),
            Change::Show(actions) => actions.into_iter().map(Into::into).collect(),
            Change::Palette(actions) => actions.into_iter().map(Into::into).collect(),
            Change::Hand(_) => panic!("the engine's, not the document's"),
        }
    };
    let red = SWATCHES.iter().find(|s| s.name == "Red").unwrap();
    let recoloured = at_after(3.0, |project| {
        let editor = editor(project, item(project), 0.0).unwrap();
        let sky = editor.clips.iter().find(|c| c.palette.as_deref() == Some("Sky")).unwrap().clone();
        actions_of(project, palette(&editor, &sky, red).unwrap())
    });
    let head = recoloured.fixtures.iter().find(|f| f.name == "Spot 1").unwrap();
    assert!(head.colour[0] > 200 && head.colour[2] < 120, "the heads red now: {:?}", head.colour);
    let level = |picture: &stage_picture::StagePicture| picture.fixtures.iter().find(|f| f.name == "Par 1").map(|f| f.intensity).unwrap();
    let faster = |project: &project::ProjectState| {
        let editor = editor(project, item(project), 0.0).unwrap();
        let amber = editor.clips.iter().find(|c| c.name == "Amber").unwrap().clone();
        assert_eq!(
            amber.effects.iter().map(|(_, name, _)| name.as_str()).collect::<Vec<_>>(),
            ["chase"],
            "its cue chases"
        );
        actions_of(project, chase_rate(&amber, 2.0).expect("a chase"))
    };
    let moments = [9.0, 9.125, 9.25, 9.375];
    let plain: Vec<f32> = moments.iter().map(|s| level(&at(*s))).collect();
    let doubled: Vec<f32> = moments.iter().map(|s| level(&at_after(*s, faster))).collect();
    assert_ne!(plain, doubled, "the chase's rate changed what plays: {plain:?} {doubled:?}");
}

/// The cue list by hand, by name through the engine: at 5 s the red plays
/// on the pars; `hand.go_to` the Blue wash takes them blue from the next
/// frames (what the hand sets wins, the heads it doesn't set stay the
/// timeline's); `hand.release` gives them back to the red.
#[test]
fn a_cue_taken_by_hand_plays_over_the_lighting_items_until_released() {
    let golden = view_fixtures::golden::golden().project;
    let engine = engine(&golden).expect("the engine opens golden");
    engine.transport.execute(TransportAction::Play).unwrap();
    let mut rendered = Vec::new();
    let mut render = |seconds: f64| {
        let mut left = (seconds * 48_000.0) as u64;
        while left > 0 {
            let step = left.min(4_800);
            engine.render_into(step, &mut rendered).unwrap();
            left -= step;
        }
    };
    let stage = || {
        let lights = engine.lights().expect("golden has lights");
        let project = engine.project.state();
        stage_picture::picture(&project.patch, &project.fixtures, |n| lights.universe(n))
    };
    let colour =
        |picture: &stage_picture::StagePicture, name: &str| picture.fixtures.iter().find(|f| f.name == name).map(|f| f.colour).unwrap();
    let hand = |action: show::HandAction| {
        engine.run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::Hand(action),
        })
    };
    render(5.0);
    let red = colour(&stage(), "Par 1");
    assert!(red[0] > 200 && red[2] < 60, "the timeline's red: {red:?}");
    let heads = colour(&stage(), "Spot 1");
    hand(show::HandAction::GoTo {
        list: view_fixtures::lighting::LIST,
        cue: show::CueId(1),
    })
    .expect("the Blue wash is in the list");
    assert_eq!(engine.hand(), Some((view_fixtures::lighting::LIST, show::CueId(1))));
    render(0.3);
    let blue = colour(&stage(), "Par 1");
    assert!(blue[2] > 200 && blue[0] < 100, "taken by hand: blue over the red: {blue:?}");
    assert_eq!(
        colour(&stage(), "Spot 1"),
        heads,
        "the heads, which the cue doesn't set, stay the timeline's"
    );
    hand(show::HandAction::Release).unwrap();
    render(0.3);
    let back = colour(&stage(), "Par 1");
    assert!(back[0] > 200 && back[2] < 60, "released: the red again: {back:?}");
    assert!(hand(show::HandAction::Back).is_err(), "nothing taken, nothing before it");
}

/// The lighting item moved in the arrangement (the `MoveItem` its drag
/// sends) plays from where it went: 8 s later (16 beats at golden's 120),
/// what played at 3 s plays at 11 s, and at 3 s it isn't playing yet.
#[test]
fn a_lighting_item_moved_in_the_arrangement_plays_from_where_it_went() {
    let moved_later = |project: &project::ProjectState| {
        let id = view_fixtures::lighting::lights_item(project).expect("golden's lights");
        let item = project.items.get(id).unwrap();
        vec![
            item::ItemAction::MoveItem {
                id,
                track: item.track,
                position: item.position + 8.0,
            }
            .into(),
        ]
    };
    let spot = |picture: &stage_picture::StagePicture| {
        let head = picture.fixtures.iter().find(|f| f.name == "Spot 1").expect("a head");
        (head.colour, head.intensity)
    };
    let (before, after) = (spot(&at(3.0)), spot(&at_after(11.0, moved_later)));
    assert_eq!(before.0, after.0, "the same colour 8 s later");
    assert!((before.1 - after.1).abs() < 0.02, "the same level 8 s later: {before:?} {after:?}");
    let not_yet = spot(&at_after(3.0, moved_later));
    assert!(
        not_yet.1 < before.1 || not_yet.0 != before.0,
        "at 3 s the moved item isn't playing: {not_yet:?} against {before:?}"
    );
}

/// The fixture tester through the engine: at 5 s the red plays on Par 1;
/// `playback.test_fixture` holds it blue above the show at once and while
/// the show plays on (the stage reads what the wire gets), the other pars
/// still the show's; `playback.release_test` gives it back to the red.
#[test]
fn a_fixture_under_test_is_held_above_the_show_until_released() {
    use fixture::{Attribute, ColorChannel};
    let golden = view_fixtures::golden::golden().project;
    let engine = engine(&golden).expect("the engine opens golden");
    engine.transport.execute(TransportAction::Play).unwrap();
    let mut rendered = Vec::new();
    let mut render = |seconds: f64| {
        let mut left = (seconds * 48_000.0) as u64;
        while left > 0 {
            let step = left.min(4_800);
            engine.render_into(step, &mut rendered).unwrap();
            left -= step;
        }
    };
    let stage = || {
        let lights = engine.lights().expect("golden has lights");
        let project = engine.project.state();
        stage_picture::picture(&project.patch, &project.fixtures, |n| lights.universe(n))
    };
    let colour =
        |picture: &stage_picture::StagePicture, name: &str| picture.fixtures.iter().find(|f| f.name == name).map(|f| f.colour).unwrap();
    let press = |action: playback::PlaybackAction| {
        engine.run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::Playback(action),
        })
    };
    render(5.0);
    let red = colour(&stage(), "Par 1");
    assert!(red[0] > 200 && red[2] < 60, "the timeline's red: {red:?}");
    let chan = stage().fixtures.iter().find(|f| f.name == "Par 1").map(|f| f.chan).unwrap();
    let emitter = |channel, value| (Attribute::ColorAdd { channel }, value);
    let values = vec![
        (Attribute::Dimmer, 1.0),
        emitter(ColorChannel::Red, 0.0),
        emitter(ColorChannel::Green, 0.0),
        emitter(ColorChannel::Blue, 1.0),
        emitter(ColorChannel::White, 0.0),
    ];
    press(playback::PlaybackAction::TestFixture {
        chan,
        values,
        raw: Vec::new(),
    })
    .expect("a test holds");
    let blue = colour(&stage(), "Par 1");
    assert!(blue[2] > 200 && blue[0] < 60, "held blue above the show's red: {blue:?}");
    render(0.5);
    let still = colour(&stage(), "Par 1");
    assert!(still[2] > 200 && still[0] < 60, "held while the show plays on: {still:?}");
    let other = colour(&stage(), "Par 2");
    assert!(other[0] > 200 && other[2] < 60, "the other pars the show's: {other:?}");
    press(playback::PlaybackAction::ReleaseTest { chan: Some(chan) }).unwrap();
    let back = colour(&stage(), "Par 1");
    assert!(back[0] > 200 && back[2] < 60, "released: the show's red again: {back:?}");
}
