//! The lists a mixer strip opens, in a window drawn by Blitz: its section
//! pressed, a row picked with the pointer, and the document and the engine
//! changed. The pictures are in `target/tmp/strip-lists`.

use super::common::{Room, engine};
use super::toolbars::drawn::{click, drawn};

use std::{cell::RefCell, rc::Rc};

use effect_face::host::Ask;
use effect_panel::PanelSurface;
use headless_window::Headless;
use project::{Project as _, ProjectState};
use timeline_view::PointerInput;
use timeline_view_model::pointing::Target;
use tool::{Button, Held};
use track::{Track, TrackId};

use crate::screen::Screen;
use crate::studio::Studio;

const DRUMS: TrackId = TrackId(1);
const KICK: TrackId = TrackId(2);
const SNARE: TrackId = TrackId(3);
const VERB: TrackId = TrackId(4);

/// [`mixing_over`] a Drums folder with a kick and a snare, and a reverb bus.
fn mixing() -> (Room, Rc<RefCell<Studio>>, Headless, Screen) {
    let within = |id, name: &str| Track {
        parent: Some(DRUMS),
        ..Track::new(id, name)
    };
    let song = ProjectState::from_parts(
        [
            Track::new(DRUMS, "Drums"),
            within(KICK, "Kick"),
            within(SNARE, "Snare"),
            Track::new(VERB, "Verb"),
        ],
        [],
    );
    mixing_over(song, (1600, 1100))
}

/// [`shown_over`] with the mixer alone.
fn mixing_over(song: ProjectState, size: (u32, u32)) -> (Room, Rc<RefCell<Studio>>, Headless, Screen) {
    shown_over(song, size, "Mix")
}

/// Cody's window, `size` big, showing `song` in `screenset`, every folder open.
pub(super) fn shown_over(song: ProjectState, size: (u32, u32), screenset: &str) -> (Room, Rc<RefCell<Studio>>, Headless, Screen) {
    let engine = engine();
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let (mut window, screen) = drawn(size, cody.clone(), screenset);
    // A song opens with its folders shut.
    let folders: Vec<TrackId> = song.tracks.all().iter().filter_map(|track| track.parent).collect();
    window.in_runtime(|| {
        for track in folders {
            screen.run_action(timeline::TimelineAction::FoldTrack { track, folded: false }.into());
        }
    });
    settle(&mut window, 50.0);
    (room, cody, window, screen)
}

/// A song whose tracks are all in one folder (a mix under its output
/// headroom) opens on the families in it, each one strip and one row. That
/// folder shut, the mixer had one strip and the arrangement one row.
#[test]
fn a_song_all_in_one_folder_opens_on_the_families_in_it() {
    let (headroom, drums, kick, vocals, lead) = (TrackId(1), TrackId(2), TrackId(3), TrackId(4), TrackId(5));
    let within = |parent, id, name: &str| Track {
        parent: Some(parent),
        ..Track::new(id, name)
    };
    let song = ProjectState::from_parts(
        [
            Track::new(headroom, "Headroom"),
            within(headroom, drums, "Drums"),
            within(drums, kick, "Kick"),
            within(headroom, vocals, "Vocals"),
            within(vocals, lead, "Lead"),
        ],
        [],
    );
    let engine = engine();
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let person = room.join(1, "Mixing");
    room.pump();
    let (mut window, screen) = drawn((1600, 1100), person.clone(), "Mix");
    settle(&mut window, 50.0);
    picture(&mut window, "one-folder.png");
    let strips: Vec<&str> = ["Headroom", "Drums", "Kick", "Vocals", "Lead"]
        .into_iter()
        .filter(|name| {
            let at = Target::parse(&format!("mixer.name[track={name}]")).expect("a target");
            window
                .in_runtime(|| crate::control::point_in(&screen, PointerInput::Place { at }))
                .is_ok()
        })
        .collect();
    assert_eq!(strips, ["Headroom", "Drums", "Vocals"], "the families, each shut");
    let studio = person.borrow();
    let view = &studio.timeline().view;
    assert_eq!(
        [headroom, drums, vocals].map(|track| view.is_folded(track)),
        [false, true, true],
        "the arrangement's rows are the same"
    );
}

pub(super) fn settle(window: &mut Headless, at_ms: f64) {
    for frame in 0..4 {
        window.settle(at_ms + f64::from(frame) * 16.0);
        let _ = window.pixels();
    }
}

/// Press `target` on the mixer (`mixer.sends[track=Kick]`).
fn press(window: &mut Headless, screen: &Screen, target: &str, at_ms: f64) {
    let at = Target::parse(target).expect("a target");
    let input = PointerInput::Press {
        at,
        held: Held::NONE,
        button: Button::Left,
        clicks: 1,
    };
    window
        .in_runtime(|| crate::control::point_in(screen, input))
        .expect("the mixer took it");
    settle(window, at_ms);
}

/// Where `target` is drawn in the window.
pub(super) fn place(window: &mut Headless, screen: &Screen, target: &str) -> (f32, f32) {
    let input = PointerInput::Place {
        at: Target::parse(target).expect("a target"),
    };
    let there = window
        .in_runtime(|| crate::control::point_in(screen, input))
        .expect("the mixer took it");
    let at = [0, 1].map(|n| there["at"][n].as_f64().expect("a point") as f32);
    (at[0], at[1])
}

/// [`press`], as a mouse does it: the button is let go a moment later, with
/// the list already open.
pub(super) fn press_by_mouse(window: &mut Headless, screen: &Screen, target: &str, at_ms: f64) {
    let at = place(window, screen, target);
    window.down(at, at_ms);
    settle(window, at_ms);
    window.up(at, at_ms + 90.0);
    settle(window, at_ms + 90.0);
}

/// `text` as a selector's value has it: a space there is between steps, so
/// one in a value is written as a hard one.
fn value(text: &str) -> String {
    text.replace(' ', "\u{a0}")
}

/// Pick the row `item` of submenu `of`.
fn pick(window: &mut Headless, of: &str, item: &str, at_ms: f64) {
    click(
        window,
        &format!("[data-menu-flyout={}] [data-menu-item={}]", value(of), value(item)),
        at_ms,
    );
}

/// The pointer on submenu `label`: its rows beside it.
fn hover(window: &mut Headless, label: &str, at_ms: f64) {
    let selector = format!("[data-menu-submenu={}]", value(label));
    let at = window.middle(&selector).unwrap_or_else(|| panic!("{label} is on the list"));
    // A list that came up under the pointer hasn't been entered.
    window.move_to((1.0, 1.0), false, at_ms);
    window.move_to(at, false, at_ms);
    settle(window, at_ms);
    assert!(
        window.find(&format!("[data-menu-flyout={}]", value(label))).is_some(),
        "{label} opened"
    );
}

pub(super) fn picture(window: &mut Headless, name: &str) {
    let out = std::path::Path::new(crate::tests::target_tmpdir()).join("strip-lists");
    std::fs::create_dir_all(&out).expect("a folder for the pictures");
    headless_window::write_png(&out.join(name), &window.pixels()).expect("pictured");
}

/// The pointer on a strip's sign has the sign's words, and nothing once it is
/// pressed: its list is there. Four strips have the room to be wide.
#[test]
fn a_sign_on_a_strip_says_what_it_is_until_its_pressed() {
    let (_room, _cody, mut window, screen) = mixing();
    settle(&mut window, 100.0);
    let (kick, snare) = ("mixer.output[track=Kick]", "mixer.output[track=Snare]");
    let (first, second) = (place(&mut window, &screen, kick), place(&mut window, &screen, snare));
    assert!((second.0 - first.0 - 120.0).abs() < 0.5, "wide: {first:?}, {second:?}");
    let rest_on = |window: &mut Headless, control: &str, now: f64| {
        let at = place(window, &screen, &format!("mixer.{control}[track=Kick]"));
        window.move_to(at, false, now);
        settle(window, now);
        crate::tips::tip_in(&window.document().borrow())
    };
    assert_eq!(rest_on(&mut window, "output", 200.0).as_deref(), Some("Output: Drums"));
    assert_eq!(rest_on(&mut window, "phase", 300.0).as_deref(), Some("Polarity: normal"));
    assert_eq!(rest_on(&mut window, "automation", 400.0).as_deref(), Some("Automation: Trim/Read"));
    assert_eq!(rest_on(&mut window, "sends", 500.0).as_deref(), Some("Sends: none"));
    picture(&mut window, "a-tall-strip.png");
    press_by_mouse(&mut window, &screen, "mixer.sends[track=Kick]", 600.0);
    assert_eq!(rest_on(&mut window, "sends", 750.0), None, "its list is open there");
}

/// The arrangement's rows are painted, as the strips are: what a pointer
/// resting on one of a row's controls is told.
#[test]
fn a_rows_control_says_what_it_is_until_its_pressed() {
    let song = ProjectState::from_parts([Track::new(KICK, "Kick"), Track::new(VERB, "Verb")], []);
    let (_room, cody, mut window, screen) = shown_over(song, (1600, 900), "Session");
    let rest_on = |window: &mut Headless, control: &str, now: f64| {
        let at = place(window, &screen, &format!("tcp:{}@{control}", KICK.0));
        window.move_to(at, false, now);
        settle(window, now);
        crate::tips::tip_in(&window.document().borrow())
    };
    assert_eq!(rest_on(&mut window, "volume", 200.0).as_deref(), Some("Volume: 0.0 dB"));
    assert_eq!(rest_on(&mut window, "pan", 300.0).as_deref(), Some("Pan: C"));
    assert_eq!(rest_on(&mut window, "routing", 400.0).as_deref(), Some("Goes to Master"));
    assert_eq!(rest_on(&mut window, "number", 500.0), None);
    assert_eq!(rest_on(&mut window, "mute", 600.0).as_deref(), Some("Mute"));
    press_by_mouse(&mut window, &screen, &format!("tcp:{}@mute", KICK.0), 700.0);
    assert!(cody.borrow().project().mixer.strip(KICK).muted, "the press is the button's");
    assert_eq!(rest_on(&mut window, "mute", 850.0), None, "said nothing over what was just pressed");
    assert_eq!(rest_on(&mut window, "solo", 950.0).as_deref(), Some("Solo"));
    assert_eq!(rest_on(&mut window, "mute", 1050.0).as_deref(), Some("Unmute"));
}

/// The FX button of a track with no effect drops the ones to add, under the
/// button and whole; the one picked is the track's, its window open.
#[test]
fn the_fx_button_of_a_bare_track_lists_effects_to_add() {
    let song = ProjectState::from_parts([Track::new(KICK, "Kick"), Track::new(VERB, "Verb")], []);
    let (_room, cody, mut window, screen) = shown_over(song, (1280, 700), "Session");
    let button = place(&mut window, &screen, &format!("tcp:{}@fx", KICK.0));
    press_by_mouse(&mut window, &screen, &format!("tcp:{}@fx", KICK.0), 200.0);
    settle(&mut window, 260.0);
    let row = window
        .find("[data-strip-list=add-effect] [data-menu-item=EQ]")
        .expect("ours, to pick");
    assert!(
        (row.0 - button.0).abs() < 60.0 && row.1 > button.1,
        "under the button: {row:?}, {button:?}"
    );
    picture(&mut window, "a-bare-tracks-fx.png");
    click(&mut window, "[data-strip-list=add-effect] [data-menu-item=EQ]", 400.0);
    settle(&mut window, 500.0);
    let blocks = |cody: &Rc<RefCell<Studio>>| {
        let owner = effect_chains::Owner::Track(KICK);
        cody.borrow()
            .project()
            .effects
            .chain(owner)
            .map_or(0, |chain| chain.lanes.iter().map(|lane| lane.blocks.len()).sum::<usize>())
    };
    assert_eq!(blocks(&cody), 1, "added");
    assert!(window.find("[data-strip-list=add-effect]").is_none(), "the list is shut");
    assert!(window.find("[data-effect-window]").is_some(), "and its window is open");
    assert!(!screen.dock().expect("its dock").shows("fx-row"), "not the page of the whole chain");
}

/// One press on the routing bars took the track out of its bus: it opens
/// where the track goes and what it sends, and changes nothing.
#[test]
fn the_routing_bars_open_a_list_and_change_nothing() {
    let (_room, cody, mut window, screen) = mixing();
    let before = cody.borrow().project().routing.clone();
    press(&mut window, &screen, "mixer.routing[track=Kick]", 200.0);
    assert!(window.find("[data-menu-item=Drums]").is_some(), "where it goes");
    assert_eq!(cody.borrow().project().routing, before, "nothing is picked yet");
    hover(&mut window, "Sends and receives", 300.0);
    picture(&mut window, "routing.png");
    assert_eq!(cody.borrow().project().routing, before);
}

/// `ver` typed over the routing list, then Enter: sent to the reverb, and
/// still going where it went. Escape takes what's typed back first.
#[test]
fn a_track_is_found_in_the_routing_list_by_typing() {
    let (_room, cody, mut window, screen) = mixing();
    press_by_mouse(&mut window, &screen, "mixer.routing[track=Kick]", 120.0);
    let typed = |window: &mut Headless, keys: &[&str], from_ms: f64| {
        for (n, key) in keys.iter().enumerate() {
            let at = from_ms + 60.0 * n as f64;
            window.key(key, at);
            settle(window, at + 5.0);
        }
    };
    typed(&mut window, &["s", "n"], 300.0);
    assert!(window.find("[data-menu-item=Snare]").is_some(), "found inside its folder");
    assert!(window.find("[data-menu-item=Verb]").is_none(), "and nothing else");
    typed(&mut window, &["Escape"], 500.0);
    assert!(
        window.find("[data-menu-submenu=Somewhere\u{a0}else]").is_some(),
        "the whole list again"
    );
    typed(&mut window, &["v", "e", "r"], 600.0);
    picture(&mut window, "routing-found.png");
    assert!(cody.borrow().project().routing.sends().is_empty(), "nothing is picked yet");
    typed(&mut window, &["Enter"], 900.0);
    let project = cody.borrow().project().clone();
    let sends: Vec<_> = project.routing.sends().iter().map(|send| (send.from, send.to_track_id())).collect();
    assert_eq!(sends, [(KICK, Some(VERB))]);
    assert!(project.routing.parent_send(KICK), "beside where it goes");
    assert!(window.find("[data-menu]").is_none(), "picked: the list shut");
}

/// Keys typed over the list are the list's, those that write nothing too:
/// Backspace once more than there are letters deleted the clips picked in the
/// arrangement, and Ctrl+A before it picked every one. With the list shut the
/// same key deletes them.
#[test]
fn keys_that_type_nothing_in_the_routing_list_leave_the_picked_clips() {
    let clip = item::ItemId(10);
    let song = ProjectState::from_parts(
        [Track::new(KICK, "Kick"), Track::new(VERB, "Verb")],
        [item::Item::new(clip, KICK, "audio", 1.0, 2.0)],
    );
    let (_room, cody, mut window, screen) = mixing_over(song, (1600, 1100));
    window.in_runtime(|| {
        let items = vec![clip];
        let how = timeline::Pick::Only;
        screen.run_action(timeline::TimelineAction::SelectItems { items, how }.into());
    });
    press_by_mouse(&mut window, &screen, "mixer.routing[track=Kick]", 120.0);
    let before = cody.borrow().project();
    let keys = ["Backspace", "Delete", "ctrl+a", "ctrl+x", "s", "Backspace", "Backspace"];
    for (n, key) in keys.into_iter().enumerate() {
        let at = 300.0 + 60.0 * n as f64;
        assert!(window.press(key, at));
        settle(&mut window, at + 5.0);
        assert_eq!(cody.borrow().project(), before, "{key} went past the list");
    }
    assert!(window.find("[data-menu]").is_some(), "the list is open still");
    window.key("Escape", 900.0);
    settle(&mut window, 910.0);
    window.key("Backspace", 1000.0);
    settle(&mut window, 1010.0);
    assert!(cody.borrow().project().items.all().is_empty(), "the clip was picked all along");
}

#[test]
fn a_strips_sends_open_and_a_track_picked_there_is_sent_to() {
    let (mut room, cody, mut window, screen) = mixing();
    press(&mut window, &screen, "mixer.sends[track=Kick]", 200.0);
    assert!(window.find("[data-menu-item=None]").is_some(), "no sends yet");
    hover(&mut window, "Send to", 300.0);
    picture(&mut window, "send-to.png");
    pick(&mut window, "Send to", "Verb", 400.0);
    let sends = cody.borrow().project().routing.sends().to_vec();
    assert_eq!(
        sends.iter().map(|send| (send.from, send.to_track_id())).collect::<Vec<_>>(),
        [(KICK, Some(VERB))]
    );
    assert!(window.find("[data-menu]").is_none(), "picked: the list shut");
    // Opened again: the send is there, and is muted from its row.
    press(&mut window, &screen, "mixer.sends[track=Kick]", 600.0);
    hover(&mut window, "Verb  0.0", 700.0);
    picture(&mut window, "a-send.png");
    pick(&mut window, "Verb  0.0", "Muted", 800.0);
    assert!(cody.borrow().project().routing.sends()[0].muted);
    room.pump();
    assert!(room.engine.project.state().routing.sends()[0].muted, "and in the engine");
}

/// A new send's level is on its strip, and the hand sets it there: dragged,
/// it's written once let go; a double click is 0 dB.
#[test]
fn a_new_sends_level_is_set_on_its_strip() {
    let song = ProjectState::from_parts((1..=6).map(|id| Track::new(TrackId(id), format!("Track {id}"))), []);
    let (_room, cody, mut window, screen) = mixing_over(song, (2560, 1440));
    let add = mixer_view_model::sends::add(&cody.borrow().project(), KICK, VERB);
    window
        .in_runtime(|| screen.answered(|screen| screen.run(add.into())))
        .expect("sent");
    settle(&mut window, 100.0);
    let gain = || cody.borrow().project().routing.sends()[0].gain;
    let input = PointerInput::Place {
        at: Target::parse("mixer.send-level[track=Track 2]").expect("a target"),
    };
    let there = window
        .in_runtime(|| crate::control::point_in(&screen, input))
        .expect("its level is on the strip");
    let [x, y] = [0, 1].map(|n| there["at"][n].as_f64().expect("a point") as f32);
    picture(&mut window, "a-sends-level.png");
    window.down((x, y), 300.0);
    settle(&mut window, 320.0);
    window.move_to((x, y + 30.0), true, 400.0);
    settle(&mut window, 420.0);
    picture(&mut window, "a-sends-level-held.png");
    assert_eq!(gain(), 1.0, "nothing is written while it's held");
    window.up((x, y + 30.0), 500.0);
    settle(&mut window, 520.0);
    assert!(gain() < 0.9, "turned down: {}", gain());
    assert!(window.find("[data-menu]").is_none(), "no list opened over it");
    let twice = PointerInput::Press {
        at: Target::parse("mixer.send-level[track=Track 2]").expect("a target"),
        held: Held::NONE,
        button: Button::Left,
        clicks: 2,
    };
    window
        .in_runtime(|| crate::control::point_in(&screen, twice))
        .expect("the mixer took it");
    settle(&mut window, 1_000.0);
    assert_eq!(gain(), 1.0, "a double click is 0 dB");
}

/// Where `target` is in the window.
fn where_is(window: &mut Headless, screen: &Screen, target: &str) -> (f32, f32) {
    let input = PointerInput::Place {
        at: Target::parse(target).expect("a target"),
    };
    let there = window
        .in_runtime(|| crate::control::point_in(screen, input))
        .unwrap_or_else(|why| panic!("{target}: {why}"));
    let [x, y] = [0, 1].map(|n| there["at"][n].as_f64().expect("a point") as f32);
    (x, y)
}

/// A double click as a hand makes one, and what it did drawn.
pub(super) fn double_click(window: &mut Headless, at: (f32, f32), at_ms: f64) {
    window.double_click(at, at_ms);
    settle(window, at_ms + 20.0);
}

/// A double click with the mouse puts each of a strip's values back.
#[test]
fn a_double_click_with_the_mouse_puts_a_strips_value_back() {
    use mixer::{MixerAction, StripId};
    let song = ProjectState::from_parts((1..=6).map(|id| Track::new(TrackId(id), format!("Track {id}"))), []);
    let (_room, cody, mut window, screen) = mixing_over(song, (2560, 1440));
    let send = mixer_view_model::sends::add(&cody.borrow().project(), KICK, VERB);
    window
        .in_runtime(|| screen.answered(|screen| screen.run(send.into())))
        .expect("sent");
    let id = cody.borrow().project().routing.sends()[0].id;
    let kick = StripId::Track(KICK);
    window
        .in_runtime(|| {
            screen.run_action(MixerAction::SetVolume { id: kick, gain: 0.25 }.into());
            screen.run_action(MixerAction::SetPan { id: kick, pan: -0.5 }.into());
            screen.run_action(MixerAction::SetTrim { id: KICK, db: 6.0 }.into());
            screen.answered(|screen| screen.run(mixer_view_model::sends::set_level(id, 0.25).into()))
        })
        .expect("turned down");
    settle(&mut window, 100.0);
    let values = || {
        let song = cody.borrow().project();
        let strip = song.mixer.strip(KICK);
        [strip.gain, strip.pan, strip.trim, song.routing.sends()[0].gain]
    };
    let mut expected = [0.25, -0.5, 6.0, 0.25];
    assert_eq!(values(), expected);
    for (n, (control, rest)) in [("fader", 1.0), ("pan", 0.0), ("trim", 0.0), ("send-level", 1.0)]
        .into_iter()
        .enumerate()
    {
        let at = where_is(&mut window, &screen, &format!("mixer.{control}[track=Track 2]"));
        double_click(&mut window, at, 1_000.0 * (n + 1) as f64);
        expected[n] = rest;
        assert_eq!(values(), expected, "{control}");
    }
}

/// A control lights up under the pointer at once: going over another one
/// asks for a frame, going on over the same one doesn't.
#[test]
fn the_pointer_over_another_control_of_a_strip_asks_for_a_frame() {
    let (_room, _cody, mut window, screen) = mixing();
    let [fader, pan] = ["fader", "pan"].map(|control| where_is(&mut window, &screen, &format!("mixer.{control}[track=Kick]")));
    window.move_to(fader, false, 200.0);
    settle(&mut window, 220.0);
    window.take_ran();
    window.move_to((fader.0 + 1.0, fader.1), false, 300.0);
    assert!(!window.take_ran(), "still the fader");
    window.move_to(pan, false, 400.0);
    assert!(window.take_ran(), "the pan");
}

/// And a track row's knob.
#[test]
fn a_double_click_with_the_mouse_puts_a_track_rows_volume_back() {
    let engine = engine();
    let song = ProjectState::from_parts([Track::new(KICK, "Kick")], []);
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let (mut window, screen) = drawn((2560, 1440), cody.clone(), "Edit");
    settle(&mut window, 50.0);
    window.in_runtime(|| {
        screen.run_action(
            mixer::MixerAction::SetVolume {
                id: mixer::StripId::Track(KICK),
                gain: 0.25,
            }
            .into(),
        );
    });
    settle(&mut window, 100.0);
    let gain = || cody.borrow().project().mixer.strip(KICK).gain;
    assert_eq!(gain(), 0.25);
    let knob = where_is(&mut window, &screen, &format!("tcp:{}@volume", KICK.0));
    double_click(&mut window, knob, 1_000.0);
    assert_eq!(gain(), 1.0);
}

/// And a knob on an effect's face.
#[test]
fn a_double_click_with_the_mouse_puts_an_effects_knob_back() {
    let (_room, cody, mut window, _screen) = an_effects_window();
    windows_own_bar(&mut window, 1_200.0);
    click(&mut window, "[data-effect-after]", 1_800.0);
    settle(&mut window, 1_850.0);
    let comp = || cody.borrow().project().effects.block(2).expect("the compressor").2.clone();
    let attack = || comp().params.get("attack").copied();
    let (x, y) = on_the_face(&window, "comp/attack");
    window.down((x, y), 2_000.0);
    window.move_to((x, y - 36.0), true, 2_100.0);
    settle(&mut window, 2_120.0);
    window.up((x, y - 36.0), 2_200.0);
    settle(&mut window, 2_220.0);
    assert!(attack().is_some_and(|ms| ms > 10.0), "turned: {:?}", attack());
    double_click(&mut window, (x, y), 3_000.0);
    assert_eq!(attack(), Some(3.0), "as the compressor comes");
}

/// A press anywhere else in the window shuts a strip's list, the
/// arrangement above the mixer included.
#[test]
fn a_press_on_another_panel_shuts_a_strips_list() {
    let (_room, _cody, mut window, screen) = mixing();
    press(&mut window, &screen, "mixer.sends[track=Kick]", 200.0);
    assert!(window.find("[data-menu]").is_some());
    window.down((900.0, 300.0), 300.0);
    window.up((900.0, 300.0), 330.0);
    settle(&mut window, 400.0);
    assert!(window.find("[data-menu]").is_none(), "shut");
}

/// A theme file saved with the mixer open: the inserts' rows are drawn and
/// pressed as it now says, and every fader stays where it was.
#[test]
fn a_saved_rack_page_moves_what_is_pressed_and_no_fader() {
    let (_room, cody, mut window, screen) = mixing();
    for effect in ["fts:eq", "fts:comp"] {
        let song = cody.borrow().project();
        let Some((_, mixer_view_model::Edit::Project(add))) =
            mixer_view_model::inserts::add(&song, effect_chains::Owner::Track(KICK), effect)
        else {
            panic!("added")
        };
        window.in_runtime(|| screen.run_action(crate::studio::named(add).expect("an action")));
    }
    for (id, gain) in [(KICK, 0.5), (SNARE, 1.4), (VERB, 0.1)] {
        window.in_runtime(|| screen.run_action(actions::Action::Mixer(mixer::MixerAction::SetVolume { id: id.into(), gain })));
    }
    // FTS's own files, in a folder that may be written to.
    let folder = tempfile::tempdir().expect("a folder");
    for (path, text) in fts_theme::FILES {
        let at = folder.path().join(path);
        std::fs::create_dir_all(at.parent().expect("a folder of it")).expect("made");
        std::fs::write(at, text).expect("written");
    }
    std::fs::write(folder.path().join("pack.styx"), fts_theme::MANIFEST).expect("its manifest");
    let look = theme::Look::open(folder.path(), None, None).expect("it reads");
    window.in_runtime(|| {
        use dioxus::prelude::WritableExt as _;
        let mut shown = screen.look;
        shown.set(std::sync::Arc::new(look));
        screen.follow_theme_files();
    });
    settle(&mut window, 300.0);
    let faders = |window: &mut Headless| {
        let places = ["Kick", "Snare", "Verb"].map(|track| place(window, &screen, &format!("mixer.fader[track={track}]")));
        let gains = [KICK, SNARE, VERB].map(|id| cody.borrow().project().mixer.strip(id).gain);
        (places, gains)
    };
    // The strips' lower part, under the inserts, as it's painted.
    let strips = |window: &mut Headless| {
        let picture = window.pixels();
        let (width, height) = (picture.width as usize, picture.height as usize);
        picture.rgba[width * 4 * (height / 2)..width * 4 * (height - 60)].to_vec()
    };
    let (before, seen) = (faders(&mut window), strips(&mut window));
    let row = window.find("[data-fx-slot-named=EQ]").expect("its row");
    let button = window.find("[data-fx-slot-list=EQ]").expect("its list's button");
    assert!(button.0 > row.0 + row.2 / 2.0, "FTS has it on the right: {button:?} in {row:?}");
    picture(&mut window, "rack-as-shipped.png");

    let page = folder.path().join("themes/console/rack.frame");
    let text = std::fs::read_to_string(&page).expect("the page");
    let saved = text
        .replace(
            r#"<Frame name="@more" x=68 w=18 h=20 bind:x="w - 18""#,
            r#"<Frame name="@more" x=0 w=18 h=20 bind:x="0""#,
        )
        .replace(
            r#"<Frame name="@lamp" w=18 h=20"#,
            r#"<Frame name="@lamp" w=18 h=20 bind:x="w - 18""#,
        )
        .replace(r#"x=79 y=5.5 w=2 h=9"#, r#"x=6 y=5.5 w=2 h=9"#)
        .replace(r#"bind:x="w - 7" bind:stroke"#, "bind:stroke")
        .replace(r#"<Ellipse name="On" x=4"#, r#"<Ellipse name="On" bind:x="w - 12" x=4"#);
    assert_ne!(saved, text);
    std::fs::write(&page, saved).expect("saved");
    window.in_runtime(|| screen.follow_theme_files());
    settle(&mut window, 500.0);
    assert_eq!(window.in_runtime(|| (screen.refused)()), None);
    picture(&mut window, "rack-saved.png");
    assert_eq!(faders(&mut window), before, "every fader where it was");
    assert!(strips(&mut window) == seen, "and painted there");
    let row = window.find("[data-fx-slot-named=EQ]").expect("its row");
    let button = window.find("[data-fx-slot-list=EQ]").expect("its list's button");
    assert!(button.0 < row.0 + 1.0, "now on the left: {button:?} in {row:?}");
    let enabled = || mixer_view_model::fx_rows(&cody.borrow().project(), effect_chains::Owner::Track(KICK))[0].enabled;
    window.down((row.0 + row.2 - 6.0, row.1 + 8.0), 600.0);
    window.up((row.0 + row.2 - 6.0, row.1 + 8.0), 620.0);
    settle(&mut window, 700.0);
    assert!(!enabled(), "the lamp is on the right");
    click(&mut window, "[data-fx-slot-list=EQ]", 900.0);
    settle(&mut window, 950.0);
    assert!(window.find("[data-menu]").is_some(), "its list, from the left");
}

/// An effect added from a strip opens in a window of its own; `×` puts it
/// away, its row opens it again and Escape does the same as the `×`.
#[test]
fn an_effect_added_from_the_strip_opens_and_its_window_closes() {
    let (_room, cody, mut window, screen) = mixing();
    click(&mut window, "[data-fx-add=Track(TrackId(2))]", 200.0);
    click(&mut window, "[data-menu-item=EQ]", 300.0);
    settle(&mut window, 400.0);
    let chains = cody.borrow().project().effects.chains().len();
    assert_eq!(chains, 1, "the EQ on the kick");
    assert!(window.find("[data-effect-window]").is_some(), "open as it's added");
    picture(&mut window, "an-effect.png");
    click(&mut window, "[data-float-close]", 500.0);
    settle(&mut window, 550.0);
    assert!(window.find("[data-effect-window]").is_none(), "closed by its ×");
    assert_eq!(window.in_runtime(|| (screen.refused)()), None);
    click(&mut window, "[data-fx-slot-named=EQ]", 700.0);
    settle(&mut window, 750.0);
    assert!(window.find("[data-effect-window]").is_some(), "its row opens it again");
    let escape = || crate::keys::chord("Escape", false, false, false, false).expect("a key");
    assert!(window.in_runtime(|| screen.key(escape(), false, false)), "Escape is the window's");
    settle(&mut window, 850.0);
    assert!(window.find("[data-effect-window]").is_none(), "closed by Escape");
}

/// More effects than a strip has room for: it counts them, and the count
/// opens them all by name; the "+" beside it adds one. A name cut short is
/// said whole to a pointer resting on it.
#[test]
fn a_strip_counts_its_effects_and_its_plus_adds_one() {
    use mixer_view_model::{Edit, inserts};
    let kick = effect_chains::Owner::Track(KICK);
    // As many strips as leave each no more than its least width.
    let others = (10..34).map(|id| Track::new(TrackId(id), format!("Track {id}")));
    let mut song = ProjectState::from_parts([Track::new(KICK, "Kick")].into_iter().chain(others), []);
    let effects = [
        "master-limiter",
        "eq",
        "comp",
        "gate",
        "saturation",
        "transient",
        "limiter",
        "eq",
        "comp",
        "gate",
        "saturation",
        "delay",
    ];
    for effect in effects {
        let Some((_, Edit::Project(add))) = inserts::add(&song, kick, &format!("fts:{effect}")) else {
            panic!("added")
        };
        song = song.apply(&add).expect("allowed");
    }
    let (_room, cody, mut window, _screen) = mixing_over(song, (1600, 520));
    settle(&mut window, 100.0);
    let of = |name: &str| format!("[{name}=Track(TrackId({}))]", KICK.0);
    let (add, all) = (of("data-fx-add"), of("data-fx-all"));
    let count_says = {
        let doc = window.document();
        let doc = doc.borrow();
        let node = doc.query_selector("[data-fx-all]").expect("a selector").expect("a count");
        let button = doc.get_node(node).and_then(|node| node.element_data()).expect("there");
        let label = button.attrs().iter().find(|attr| &*attr.name.local == "aria-label");
        label.expect("a label").value.to_string()
    };
    assert_eq!(count_says, "12 FX ▾");
    let (plus, count) = (window.find(&add).expect("a plus"), window.find(&all).expect("a count"));
    assert!(plus.0 + plus.2 <= count.0 + 0.5, "side by side: {plus:?}, {count:?}");

    window.move_to((plus.0 + 40.0, plus.1 + 30.0), false, 150.0);
    settle(&mut window, 200.0);
    assert_eq!(
        crate::tips::tip_in(&window.document().borrow()).as_deref(),
        Some("True peak limiter"),
        "the first row's name, cut"
    );

    click(&mut window, &all, 300.0);
    settle(&mut window, 350.0);
    picture(&mut window, "all-its-effects.png");
    click(&mut window, "[data-menu-item=Delay]", 400.0);
    settle(&mut window, 450.0);
    assert!(
        window.find("[data-effect-window]").is_some(),
        "the last one's window, out of sight on the strip"
    );
    click(&mut window, "[data-float-close]", 500.0);
    settle(&mut window, 550.0);

    click(&mut window, &add, 700.0);
    click(&mut window, "[data-menu-item=EQ]", 800.0);
    settle(&mut window, 900.0);
    assert_eq!(mixer_view_model::fx_rows(&cody.borrow().project(), kick).len(), 13, "one more");
}

/// Where an effect's window goes, with plain numbers: right of its strip,
/// left of it where the strips end, over the master when neither fits, and
/// one asked for from a track's row only clear of the strip.
#[test]
fn an_effects_window_belongs_beside_its_strip() {
    use crate::screen::{OpenedFrom, StripAcross, beside_strip};
    let effect = dock_model::dockspace::Rect::new(160.0, 12.0, 1120.0, 760.0);
    let strip = |left: f32, end: f32, wide: f32| StripAcross {
        left,
        right: left + 86.0,
        end,
        wide,
    };
    let from_strip = |at: StripAcross| beside_strip(effect, at, OpenedFrom::Strip);
    assert_eq!(from_strip(strip(2900.0, 4800.0, 5120.0)), 2992.0, "right of it");
    assert_eq!(from_strip(strip(4700.0, 4800.0, 5120.0)), 3574.0, "left of it at the end");
    assert_eq!(from_strip(strip(1100.0, 2230.0, 2560.0)), 1192.0, "over the master, not over it");
    assert_eq!(from_strip(strip(600.0, 1110.0, 1440.0)), 314.0, "no room: the side with more");
    let elsewhere = |at: StripAcross| beside_strip(effect, at, OpenedFrom::Elsewhere);
    assert_eq!(elsewhere(strip(2900.0, 4800.0, 5120.0)), 160.0, "clear of it already");
    assert_eq!(elsewhere(strip(400.0, 4800.0, 5120.0)), 492.0, "it would cover it");
}

/// An effect added on a strip opens its window by that strip, whichever end
/// of the mixer it's at, under the arrangement or beside it.
#[test]
fn an_effects_window_opens_by_its_strip_wherever_the_mixer_is() {
    for (size, strips) in [((2560, 1440), [3, 22]), ((3840, 1080), [2, 8])] {
        for (n, track) in strips.into_iter().enumerate() {
            let song = ProjectState::from_parts((1..=24).map(|id| Track::new(TrackId(id), format!("Track {id}"))), []);
            let (_room, _cody, mut window, _screen) = mixing_over(song, size);
            let add = format!("[data-fx-add=Track(TrackId({track}))]");
            let (left, _, width, _) = window.find(&add).unwrap_or_else(|| panic!("strip {track} in sight at {size:?}"));
            click(&mut window, &add, 200.0);
            click(&mut window, "[data-menu-item=EQ]", 300.0);
            settle(&mut window, 400.0);
            let (x, _, w, _) = window.find("[data-effect-window]").expect("open");
            picture(&mut window, &format!("by-its-strip-{}-{n}.png", size.0));
            let apart = (x - (left + width)).max(left - (x + w));
            assert!(
                (0.0..100.0).contains(&apart),
                "strip {track} at {left}, its window {x} to {} at {size:?}",
                x + w
            );
        }
    }
}

/// How big an effect's window opens, with plain numbers: as made over a big
/// main window, over a small one two thirds of it at most and in its shape.
#[test]
fn an_effects_window_leaves_a_small_main_window_in_sight() {
    use crate::screen::beside_the_song;
    let effect = dock_model::dockspace::Rect::new(160.0, 12.0, 1120.0, 760.0);
    // The last one has said no size yet: its bars are all that's known.
    for big in [(1920.0, 1200.0), (2560.0, 1440.0), (3440.0, 1440.0), (0.0, 96.0)] {
        for room in [None, Some(962.0), Some(700.0)] {
            assert_eq!(beside_the_song(effect, big, room), effect, "as made at {big:?}, {room:?} beside it");
        }
    }
    for (width, height) in [(1280.0, 800.0), (1440.0, 900.0), (900.0, 1400.0)] {
        let opened = beside_the_song(effect, (width, height), None);
        assert!(
            opened.w <= width * 2.0 / 3.0 + 0.1 && opened.h <= height * 2.0 / 3.0 + 0.1,
            "{opened:?} at {width} by {height}"
        );
        let shape = |rect: dock_model::dockspace::Rect| rect.w / (rect.h - 30.0);
        assert!((shape(opened) - shape(effect)).abs() < 0.001, "its shape at {width} by {height}");
    }
    let beside = |room: f32| beside_the_song(effect, (1280.0, 800.0), Some(room)).w;
    let two_thirds = beside(1200.0);
    assert_eq!(beside(700.0), 700.0, "beside its strip");
    assert_eq!(beside(400.0), two_thirds, "too small to read there: over it");
}

/// Over a small main window an effect's window leaves its strip in sight; one
/// a hand has put somewhere opens there again, over a small one too.
#[test]
fn an_effects_window_over_a_small_main_window_leaves_its_strip_in_sight() {
    // What's drawn here is the main window below its own bar.
    let bar = (crate::tab_strip::STRIP_H + crate::tab_strip::CONTROL_BAR_H) as u32;
    for size in [(1280, 800), (1440, 900), (3440, 1440)] {
        for track in [1, 6] {
            let song = ProjectState::from_parts((1..=24).map(|id| Track::new(TrackId(id), format!("Track {id}"))), []);
            let (_room, _cody, mut window, _screen) = mixing_over(song, (size.0, size.1 - bar));
            let add = format!("[data-fx-add=Track(TrackId({track}))]");
            let (left, _, width, _) = window.find(&add).unwrap_or_else(|| panic!("strip {track} in sight at {size:?}"));
            click(&mut window, &add, 200.0);
            click(&mut window, "[data-menu-item=EQ]", 300.0);
            settle(&mut window, 400.0);
            let at = |window: &Headless| window.find("[data-effect-window]").expect("open");
            let (x, y, w, h) = at(&window);
            picture(&mut window, &format!("over-{}-{track}.png", size.0));
            assert!(
                x >= left + width || x + w <= left,
                "strip {track} at {left}, {width} wide; its window {x} to {} at {size:?}",
                x + w
            );
            let (most_w, most_h) = (size.0 as f32 * 2.0 / 3.0, size.1 as f32 * 2.0 / 3.0);
            assert!(w <= most_w + 1.0 && h <= most_h + 1.0, "{w} by {h} at {size:?}");
            // Without its edges and title, what's in it is 1118 by 730.
            assert!((w / h - 1118.0 / 730.0).abs() < 0.01, "its shape, {w} by {h} at {size:?}");
            let close = window.middle("[data-float-close]").expect("its title");
            let (title, put) = ((close.0 - 200.0, close.1), (close.0 - 260.0, close.1 + 40.0));
            window.down(title, 1_300.0);
            settle(&mut window, 1_320.0);
            window.move_to(put, true, 1_400.0);
            settle(&mut window, 1_420.0);
            window.up(put, 1_500.0);
            settle(&mut window, 1_520.0);
            let moved = at(&window);
            assert_ne!(moved, (x, y, w, h), "it went with the hand at {size:?}");
            click(&mut window, "[data-float-close]", 1_700.0);
            settle(&mut window, 1_750.0);
            click(&mut window, "[data-fx-slot-named=EQ]", 1_900.0);
            settle(&mut window, 1_950.0);
            assert_eq!(at(&window), moved, "where it was put at {size:?}");
        }
    }
}

/// A chain on the first track with a `kind` and an EQ after it, in this
/// `screenset` of a main window this big.
fn chained_before_an_eq(kind: &str, size: (u32, u32), screenset: &str) -> (Room, Rc<RefCell<Studio>>, Headless, Screen) {
    let song = ProjectState::from_parts((1..=8).map(|id| Track::new(TrackId(id), format!("Track {id}"))), []);
    let (mut room, cody, mut window, screen) = shown_over(song, size, screenset);
    for (id, name, kind) in [("10", "First", kind), ("11", "Second", "eq")] {
        let action = signal::ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block: signal::Block {
                name: name.into(),
                ..signal::Block::signal(id, kind)
            },
            at: None,
        };
        let owner = effect_chains::Owner::Track(TrackId(1));
        window.in_runtime(|| screen.run_action(actions::Action::Effects(effect_chains::EffectsAction { owner, action })));
    }
    room.pump();
    settle(&mut window, 200.0);
    (room, cody, window, screen)
}

/// The same in the mixer, the first's window open.
fn before_an_eq(kind: &str, size: (u32, u32)) -> (Room, Rc<RefCell<Studio>>, Headless, Screen) {
    let (room, cody, mut window, screen) = chained_before_an_eq(kind, size, "Mix");
    click(&mut window, "[data-fx-slot-named=First]", 300.0);
    settle(&mut window, 400.0);
    (room, cody, window, screen)
}

/// The one effect's window that's open, as the panels have it.
fn effects_bounds(window: &mut Headless, screen: &Screen) -> dock_model::dockspace::Rect {
    window.in_runtime(|| {
        let space = screen.shown_dock().expect("a dock").space();
        assert_eq!(space.floats.len(), 1, "one window");
        space.floats[0].bounds
    })
}

/// That window put where `change` says, as a hand's drag does.
fn put_the_effect(window: &mut Headless, screen: &Screen, at_ms: f64, change: impl FnOnce(&mut dock_model::dockspace::Rect)) {
    window.in_runtime(|| {
        let dock = screen.shown_dock().expect("a dock");
        dock.edit(|space| change(&mut space.floats[0].bounds));
    });
    settle(window, at_ms);
}

/// That window on effect `block`, as the arrows in its bar do.
fn step_to(window: &mut Headless, screen: &Screen, at_ms: f64, block: u64) -> dock_model::dockspace::Rect {
    window.in_runtime(|| {
        let dock = screen.shown_dock().expect("a dock");
        let panel = dock.space().of_kind("effect").next().expect("its window").id;
        dock.set_state(panel, block.to_string());
    });
    settle(window, at_ms);
    effects_bounds(window, screen)
}

/// What a hand did to the effects' windows on screen.
fn done_by_hand(window: &mut Headless, screen: &Screen) -> song_view::ByHand {
    window.in_runtime(|| screen.by_hand(&screen.shown_dock().expect("a dock").space()))
}

/// A drum kit and a bass channel aren't drawn smaller in a smaller window,
/// they are cut off: theirs opens as big as they are, or as high as the main
/// window lets it be.
#[test]
fn an_effect_that_has_one_size_is_shown_whole_over_a_small_main_window() {
    let bar = (crate::tab_strip::STRIP_H + crate::tab_strip::CONTROL_BAR_H) as u32;
    for (kind, whole) in [("layers", (916.0, 738.0)), ("bass-channel", (1120.0, 620.0_f32))] {
        for size in [(1280, 800), (1440, 900), (1920, 1080)] {
            let (_room, _cody, mut window, screen) = before_an_eq(kind, (size.0, size.1 - bar));
            let opened = effects_bounds(&mut window, &screen);
            picture(&mut window, &format!("whole-{kind}-{}.png", size.0));
            // Less the line along the bottom and a rim above and below.
            let highest = (size.1 - bar) as f32 - 22.0 - 12.0;
            assert_eq!((opened.w, opened.h), (whole.0, whole.1.min(highest)), "{kind} at {size:?}");
        }
    }
}

/// The effect before or after it in the same window has the size it would
/// have had, opened by itself.
#[test]
fn the_next_effect_in_the_window_has_its_own_size() {
    for size in [(2560, 1440), (1280, 726)] {
        let alone = {
            let (_room, _cody, window, _screen) = before_an_eq("eq", size);
            window.find("[data-effect-window]").map(|(_, _, w, h)| (w, h)).expect("open")
        };
        let (_room, _cody, mut window, _screen) = before_an_eq("bass-channel", size);
        let of = |window: &Headless| window.find("[data-effect-window]").map(|(_, _, w, h)| (w, h)).expect("open");
        let first = of(&window);
        assert_ne!(first, alone, "a bass channel's is another size");
        click(&mut window, "[data-effect-after]", 1_000.0);
        settle(&mut window, 1_100.0);
        assert!(window.find("[data-effect-window=11]").is_some(), "the EQ's");
        assert_eq!(of(&window), alone, "at {size:?}");
        windows_own_bar(&mut window, 1_200.0);
        click(&mut window, "[data-effect-before]", 2_000.0);
        settle(&mut window, 2_100.0);
        assert_eq!(of(&window), first, "and back at {size:?}");
    }
}

/// Moved, closed and opened again, an effect's window is where it was put;
/// its size is still each effect's own.
#[test]
fn a_window_moved_by_hand_still_has_room_for_the_next_effect() {
    let (_room, _cody, mut window, _screen) = before_an_eq("bass-channel", (1280, 726));
    let at = |window: &Headless| window.find("[data-effect-window]").expect("open");
    let whole = at(&window);
    click(&mut window, "[data-effect-after]", 1_000.0);
    settle(&mut window, 1_100.0);
    let close = window.middle("[data-float-close]").expect("its title");
    let (title, put) = ((close.0 - 200.0, close.1), (close.0 - 230.0, close.1 + 30.0));
    window.down(title, 1_300.0);
    settle(&mut window, 1_320.0);
    window.move_to(put, true, 1_400.0);
    settle(&mut window, 1_420.0);
    window.up(put, 1_500.0);
    settle(&mut window, 1_520.0);
    let moved = at(&window);
    click(&mut window, "[data-float-close]", 1_700.0);
    settle(&mut window, 1_750.0);
    click(&mut window, "[data-fx-slot-named=Second]", 1_900.0);
    settle(&mut window, 1_950.0);
    assert_eq!(at(&window), moved, "where it was put");
    windows_own_bar(&mut window, 2_100.0);
    click(&mut window, "[data-effect-before]", 3_000.0);
    settle(&mut window, 3_100.0);
    let bass = at(&window);
    assert_eq!((bass.2, bass.3), (whole.2, whole.3), "the bass channel is whole");
}

/// The size a hand gave an effect's window is that effect's: shown less high
/// for another in the same window, moved there, closed and opened again.
#[test]
fn a_size_a_hand_gave_an_effects_window_stays() {
    let (_room, _cody, mut window, screen) = before_an_eq("bass-channel", (2560, 1440));
    step_to(&mut window, &screen, 1_000.0, 11);
    put_the_effect(&mut window, &screen, 1_100.0, |bounds| (bounds.w, bounds.h) = (1200.0, 900.0));
    let size = |bounds: dock_model::dockspace::Rect| (bounds.w, bounds.h);
    let bass = step_to(&mut window, &screen, 1_200.0, 10);
    assert_eq!(size(bass), (1200.0, 620.0), "no higher than it is");
    put_the_effect(&mut window, &screen, 1_300.0, |bounds| bounds.x += 50.0);
    let moved = step_to(&mut window, &screen, 1_400.0, 11);
    assert_eq!((size(moved), moved.x), ((1200.0, 900.0), bass.x + 50.0), "moved on the way");

    click(&mut window, "[data-float-close]", 1_500.0);
    settle(&mut window, 1_600.0);
    window.in_runtime(|| screen.open_effect(effect_chains::BlockId(11), crate::screen::OpenedFrom::Strip));
    settle(&mut window, 1_700.0);
    assert_eq!(effects_bounds(&mut window, &screen), moved, "opened again");
    step_to(&mut window, &screen, 1_800.0, 10);
    let by_hand = song_view::ByHand {
        placed: vec![10],
        sized: vec![10],
    };
    assert_eq!(
        done_by_hand(&mut window, &screen),
        by_hand,
        "the one shown there now is where a hand put it"
    );
}

/// The mixer hidden and shown again puts back the panels as they were
/// then, and the effect shown in its window since: no hand did that.
#[test]
fn the_mixer_shown_again_is_no_hand_on_an_effects_window() {
    let (_room, _cody, mut window, screen) = chained_before_an_eq("bass-channel", (1280, 726), "Edit");
    window.in_runtime(|| screen.open_effect(effect_chains::BlockId(11), crate::screen::OpenedFrom::Elsewhere));
    settle(&mut window, 300.0);
    let eq = effects_bounds(&mut window, &screen);
    window.in_runtime(|| screen.toggle_panel("mixer")).expect("it hides");
    settle(&mut window, 400.0);
    let bass = step_to(&mut window, &screen, 500.0, 10);
    assert_ne!((bass.w, bass.h), (eq.w, eq.h));
    window.in_runtime(|| screen.toggle_panel("mixer")).expect("it shows");
    settle(&mut window, 600.0);
    let shown = step_to(&mut window, &screen, 700.0, 11);
    assert_eq!((shown.w, shown.h), (eq.w, eq.h));
    let shown = step_to(&mut window, &screen, 800.0, 10);
    assert_eq!((shown.w, shown.h), (bass.w, bass.h), "the bass channel is whole");
    assert_eq!(done_by_hand(&mut window, &screen), song_view::ByHand::default());
}

/// An effect's window put somewhere by hand opens there again.
#[test]
fn an_effects_window_moved_by_hand_opens_where_it_was_put() {
    let (_room, _cody, mut window, _screen) = an_effects_window();
    let at = |window: &Headless| window.find("[data-effect-window]").map(|(x, y, ..)| (x, y)).expect("open");
    let was = at(&window);
    let close = window.middle("[data-float-close]").expect("its title");
    let title = (close.0 - 300.0, close.1);
    window.down(title, 1_300.0);
    settle(&mut window, 1_320.0);
    let put = (title.0 + 60.0, title.1 + 90.0);
    window.move_to(put, true, 1_400.0);
    settle(&mut window, 1_420.0);
    window.up(put, 1_500.0);
    settle(&mut window, 1_520.0);
    let moved = at(&window);
    assert_ne!(moved, was, "it went with the hand");
    click(&mut window, "[data-float-close]", 1_700.0);
    settle(&mut window, 1_750.0);
    click(&mut window, "[data-fx-slot-named=EQ]", 1_900.0);
    settle(&mut window, 1_950.0);
    assert_eq!(at(&window), moved, "where it was put");
}

/// The kick through an EQ with a cut in it and a compressor, the EQ's window
/// open.
fn an_effects_window() -> (Room, Rc<RefCell<Studio>>, Headless, Screen) {
    let (room, cody, mut window, screen) = mixing();
    for (n, effect) in ["EQ", "Compressor"].into_iter().enumerate() {
        let at = 200.0 + n as f64 * 400.0;
        click(&mut window, "[data-fx-add=Track(TrackId(2))]", at);
        click(&mut window, &format!("[data-menu-item={effect}]"), at + 100.0);
        settle(&mut window, at + 200.0);
        click(&mut window, "[data-float-close]", at + 300.0);
        settle(&mut window, at + 350.0);
    }
    let cut = signal::ChainAction::EditBlock {
        layer: signal::MAIN.into(),
        block: "1".into(),
        changes: vec![("gain_1".into(), -6.0)],
        editor: None,
    };
    window.in_runtime(|| {
        screen.run_action(actions::Action::Effects(effect_chains::EffectsAction {
            owner: effect_chains::Owner::Track(KICK),
            action: cut,
        }))
    });
    click(&mut window, "[data-fx-slot-named=EQ]", 1_100.0);
    settle(&mut window, 1_150.0);
    (room, cody, window, screen)
}

#[test]
fn stepping_from_the_face_leaves_both_effects_as_they_were() {
    let (_room, studio, mut window, _screen) = an_effects_window();
    let settings = || studio.borrow().project().effects.clone();
    let before = settings();
    picture(&mut window, "effect-steps.png");
    for (what, block, at) in [(Ask::EffectAfter, 2, 1300.0), (Ask::EffectBefore, 1, 1600.0)] {
        ask(&mut window, what, at);
        assert!(window.find(&format!("[data-effect-window={block}]")).is_some());
        assert!(window.find("[data-effect-after]").is_none());
        assert_eq!(settings(), before);
    }
}

/// The other of the EQ's two settings isn't the compressor's, shown next in
/// the same window.
#[test]
fn an_effects_other_setting_isnt_the_next_ones() {
    let (_room, cody, mut window, _screen) = an_effects_window();
    let comp = || cody.borrow().project().effects.block(2).expect("the compressor").2.clone();
    let before = comp();
    ask(&mut window, Ask::CompareB, 1_300.0);
    windows_own_bar(&mut window, 1_500.0);
    assert!(window.find("[data-effect-compare=true]").is_some(), "the EQ's B is heard");
    click(&mut window, "[data-effect-after]", 2_100.0);
    settle(&mut window, 2_150.0);
    assert!(window.find("[data-effect-window=2]").is_some(), "the compressor's");
    for (to, at) in [(Ask::CompareB, 2_300.0), (Ask::CompareA, 2_500.0)] {
        ask(&mut window, to, at);
        assert_eq!(comp(), before, "its own settings");
    }
}

/// The window's own bar, once out, is out for the next effect and for the
/// next window too, till it's put away.
#[test]
fn an_effects_window_keeps_its_own_bar_out_till_it_is_put_away() {
    let (_room, _cody, mut window, screen) = an_effects_window();
    let titled = |window: &mut Headless, name: &str| {
        assert!(window.tree().elements.iter().any(|element| element.text == name), "{name}");
        assert_eq!(window.in_runtime(|| screen.front_effect_title()).as_deref(), Some(name));
    };
    titled(&mut window, "EQ · Kick");
    let out = |window: &Headless| window.find("[data-effect-after]").is_some();
    windows_own_bar(&mut window, 1_200.0);
    click(&mut window, "[data-effect-after]", 1_800.0);
    settle(&mut window, 1_850.0);
    assert!(window.find("[data-effect-window=2]").is_some() && out(&window), "the next effect");
    titled(&mut window, "Compressor · Kick");
    picture(&mut window, "an-effects-own-bar.png");
    click(&mut window, "[data-effect-before]", 2_000.0);
    settle(&mut window, 2_050.0);
    assert!(window.find("[data-effect-window=1]").is_some() && out(&window), "and back");
    titled(&mut window, "EQ · Kick");
    click(&mut window, "[data-float-close]", 2_200.0);
    settle(&mut window, 2_250.0);
    click(&mut window, "[data-fx-slot-named=Compressor]", 2_400.0);
    settle(&mut window, 2_450.0);
    assert!(out(&window), "another window");
    toggle_own_bar(&mut window, 2_600.0);
    assert!(!out(&window), "put away");
    click(&mut window, "[data-float-close]", 3_200.0);
    settle(&mut window, 3_250.0);
    click(&mut window, "[data-fx-slot-named=EQ]", 3_400.0);
    settle(&mut window, 3_450.0);
    assert!(
        window.find("[data-effect-window=1]").is_some() && !out(&window),
        "and away from then on"
    );
}

/// The face's own head stands for the window's bars. They come back as they
/// do for a hand: the sign at the head's right end opens the face's drawer,
/// and "Views and routing" in it asks for them. The drawer is shut again.
fn windows_own_bar(window: &mut Headless, at_ms: f64) {
    assert!(window.find("[data-effect-after]").is_none(), "the face's head stands for it");
    toggle_own_bar(window, at_ms);
    assert!(window.find("[data-effect-after]").is_some(), "the window's own bar");
}

fn toggle_own_bar(window: &mut Headless, at_ms: f64) {
    let sign = |panel: &PanelSurface| Some((panel.size().0 - 29.0, 24.0));
    press_the_face(window, sign, at_ms);
    ask(window, Ask::More, at_ms + 200.0);
    press_the_face(window, sign, at_ms + 400.0);
}

/// Press what asks `what` of the window, on the face.
fn ask(window: &mut Headless, what: Ask, at_ms: f64) {
    press_the_face(window, |panel| panel.centre_of(what.address()), at_ms);
}

fn press_the_face(window: &mut Headless, place: impl FnOnce(&PanelSurface) -> Option<(f64, f64)>, at_ms: f64) {
    let at = place_on_the_face(window, place);
    window.down(at, at_ms);
    settle(window, at_ms + 20.0);
    window.up(at, at_ms + 80.0);
    settle(window, at_ms + 100.0);
}

/// Where the control of `address` is on the effect's face drawn in `window`.
fn on_the_face(window: &Headless, address: &str) -> (f32, f32) {
    place_on_the_face(window, |panel| panel.centre_of(address))
}

/// Where a place of the effect's face is in `window`: the drawing is fitted
/// in the middle of its box.
fn place_on_the_face(window: &Headless, place: impl FnOnce(&PanelSurface) -> Option<(f64, f64)>) -> (f32, f32) {
    let tree = window.tree();
    let id = tree
        .elements
        .iter()
        .find_map(|element| element.attr("data-package"))
        .expect("a face");
    let library = crate::faces::library_read();
    let panel = PanelSurface::new(library.find(id).expect("its package").clone());
    let (cx, cy) = place(&panel).expect("it is on the face");
    let (w, h) = panel.size();
    let (left, top, width, height) = window.find("[data-package]").expect("in sight");
    let (width, height) = (f64::from(width), f64::from(height));
    let fit = (width / w).min(height / h);
    let x = (width - w * fit) / 2.0 + cx * fit;
    let y = (height - h * fit) / 2.0 + cy * fit;
    (left + x as f32, top + y as f32)
}

#[test]
fn turning_the_compressor_in_the_strip_is_one_undo() {
    let (_room, studio, mut window, _screen) = an_effects_window();
    click(&mut window, "[data-float-close]", 1300.0);
    settle(&mut window, 1350.0);
    let (x, y, w, h) = window.find("[data-fx-slot-named=Compressor]").expect("the insert");
    let menu = (x + w - 6.0, y + h / 2.0);
    window.down(menu, 1400.0);
    window.up(menu, 1440.0);
    settle(&mut window, 1450.0);
    click(&mut window, &format!("[data-menu-item={}]", value("Controls in the strip")), 1600.0);
    settle(&mut window, 1700.0);
    picture(&mut window, "compressor-in-strip.png");
    let at = window.middle("[data-phone-knob=comp/ratio]").expect("the ratio");
    one_turn(&mut window, studio, at);
}

/// A knob dragged on an effect's face is one undo, however many values it
/// went through.
#[test]
fn a_knob_dragged_on_an_effects_face_is_one_undo() {
    let (_room, cody, mut window, _screen) = an_effects_window();
    windows_own_bar(&mut window, 1_200.0);
    click(&mut window, "[data-effect-after]", 1_800.0);
    settle(&mut window, 1_850.0);
    let at = on_the_face(&window, "comp/attack");
    one_turn(&mut window, cody, at);
}

fn one_turn(window: &mut Headless, studio: Rc<RefCell<Studio>>, (x, y): (f32, f32)) {
    let comp = || studio.borrow().project().effects.block(2).expect("the compressor").2.clone();
    let before = comp();
    window.down((x, y), 2_000.0);
    for n in 1..=6_u8 {
        let at = 2_000.0 + f64::from(n) * 60.0;
        window.move_to((x, y - f32::from(n) * 6.0), true, at);
        settle(window, at);
    }
    window.up((x, y - 36.0), 2_500.0);
    settle(window, 2_520.0);
    assert_ne!(comp().params, before.params, "the knob turned");
    let turned = comp();
    // With its window in front the keys that take back and bring again are
    // the song's still.
    assert!(window.press("ctrl+z", 2_700.0));
    settle(window, 2_720.0);
    assert_eq!(comp(), before, "the drag taken back whole");
    assert!(window.press("ctrl+shift+z", 2_900.0));
    settle(window, 2_920.0);
    assert_eq!(comp(), turned, "and brought again");
}

/// The master's panel is one strip wide: its insert list opens beside it,
/// whole, and an effect is picked there with the pointer.
#[test]
fn the_masters_lists_open_whole_over_the_tracks() {
    let (_room, cody, mut window, _screen) = mixing();
    click(&mut window, "[data-fx-add=Master]", 200.0);
    picture(&mut window, "the-masters.png");
    let list = window
        .tree()
        .elements
        .iter()
        .find(|element| element.attr("data-menu").is_some())
        .map(|element| (element.rect, element.shown))
        .expect("the list is open");
    assert_eq!(list.0, list.1, "and not cut off");
    click(&mut window, "[data-menu-item=EQ]", 300.0);
    settle(&mut window, 400.0);
    let owners: Vec<_> = cody.borrow().project().effects.chains().iter().map(|chain| chain.owner).collect();
    assert_eq!(owners, [effect_chains::Owner::Master]);
}

/// A track with a finished mix on it, whatever it's called, can be made the
/// reference from its strip.
#[test]
fn a_strips_own_list_offers_its_track_as_the_reference() {
    let (_room, _cody, mut window, screen) = mixing();
    let input = PointerInput::Press {
        at: Target::parse("mixer.name[track=Verb]").expect("a target"),
        held: Held::NONE,
        button: Button::Right,
        clicks: 1,
    };
    window
        .in_runtime(|| crate::control::point_in(&screen, input))
        .expect("the mixer took it");
    settle(&mut window, 200.0);
    picture(&mut window, "reference.png");
    assert!(window.find("[data-menu-item=Reference]").is_some());
}

/// A right press on a fader offers it to a controller: the next knob moved
/// is its own from then on, and its list says so and takes it away again.
#[test]
fn a_fader_is_learned_from_its_own_list() {
    let (room, cody, window, _screen) = mixing();
    drop(window);
    let (mut window, screen) = super::window_point::draw_with_hub(cody.clone(), "Mix", Some(room.hub.clone()));
    let unfold = timeline::TimelineAction::FoldTrack {
        track: DRUMS,
        folded: false,
    };
    window.in_runtime(|| screen.run_action(unfold.into()));
    settle(&mut window, 100.0);
    let engine = room.engine.clone();
    let knobs = serde_json::from_value(serde_json::json!({
        "id": "knobs", "name": "Knobs", "wire": "midi", "controls": [], "bank_size": 8
    }));
    let surface = knobs.expect("a surface");
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: control_surface::SurfaceAction::AddSurface { surface }.into(),
        })
        .expect("added");
    let right = |window: &mut Headless, target: &str, at_ms: f64| {
        let input = PointerInput::Press {
            at: Target::parse(target).expect("a target"),
            held: Held::NONE,
            button: Button::Right,
            clicks: 1,
        };
        window
            .in_runtime(|| crate::control::point_in(&screen, input))
            .expect("the mixer took it");
        settle(window, at_ms);
    };
    let row = |label: &str| format!("[data-menu-item={}]", value(label));
    right(&mut window, "mixer.fader[track=Kick]", 200.0);
    picture(&mut window, "learn-list.png");
    click(&mut window, &row("Learn a knob or fader…"), 300.0);
    settle(&mut window, 400.0);
    picture(&mut window, "learn-waiting.png");
    let waits = |window: &mut Headless| window.find("[data-learn-waiting]").is_some();
    let said = window
        .tree()
        .elements
        .iter()
        .filter(|e| e.attr("data-learn-waiting").is_some())
        .count();
    assert_eq!(said, 1, "it says so, once");

    let knob = |value| engine.surface_bytes("knobs", &[0xb0, 21, value]);
    assert!(knob(100).is_empty());
    let gone = (0..300).any(|look| {
        settle(&mut window, 500.0 + 100.0 * f64::from(look));
        !waits(&mut window)
    });
    assert!(gone, "heard");
    for value in [127, 20] {
        assert!(knob(value).is_empty());
    }
    let gain = |track| engine.project.state().mixer.strip(track).gain;
    assert!(gain(KICK) < 0.5, "it's the knob's: {}", gain(KICK));
    assert_eq!(gain(SNARE), 1.0);

    right(&mut window, "mixer.fader[track=Kick]", 40_000.0);
    picture(&mut window, "learned.png");
    click(&mut window, &row("Knobs, CC 21"), 40_100.0);
    assert!(knob(60).is_empty());
    assert!(
        gain(KICK) < 0.5 && engine.control_surfaces().all()[0].mappings.is_empty(),
        "nobody's"
    );
    // The strip's own list has every control a knob can work.
    right(&mut window, "mixer.name[track=Kick]", 40_300.0);
    hover(&mut window, "Controller", 40_400.0);
    picture(&mut window, "learn-strip.png");
    drop(cody);
}

/// A menu takes the keys as it opens and gives them back as it goes: after
/// a pick, with nothing clicked, the keyboard is the window's again.
#[test]
fn the_keys_are_the_windows_again_after_a_pick_from_a_menu() {
    let (_room, _cody, mut window, _screen) = mixing();
    click(&mut window, "[data-fx-add=Track(TrackId(2))]", 200.0);
    click(&mut window, "[data-menu-item=EQ]", 300.0);
    settle(&mut window, 400.0);
    assert!(window.find("[data-effect-window]").is_some(), "open as it's added");
    window.key("Escape", 500.0);
    settle(&mut window, 550.0);
    assert!(
        window.find("[data-effect-window]").is_none(),
        "closed by a key pressed straight after"
    );
}

/// The last strip shown in a small window, over thirty tracks beside each
/// other, the master and its loudness at their right: its lists open to the left and up, whole, and the last track
/// is picked there with the pointer.
#[test]
fn the_last_track_is_reached_from_the_rightmost_strip_of_a_small_window() {
    let tracks = (1..=30).map(|n| Track::new(TrackId(n), format!("T{n}")));
    let (_room, cody, mut window, screen) = mixing_over(ProjectState::from_parts(tracks, []), (900, 620));
    // Strips are 86 wide: the eighth is the last beside the master.
    press(&mut window, &screen, "mixer.sends[track=T8]", 200.0);
    hover(&mut window, "Send to", 300.0);
    hover(&mut window, "T22 … T30", 400.0);
    picture(&mut window, "at-the-edge.png");
    for list in window
        .tree()
        .elements
        .iter()
        .filter(|element| element.attr("data-menu-flyout").is_some() || element.attr("data-menu").is_some())
    {
        let (x, y, w, h) = list.rect;
        assert!(
            x >= 0.0 && y >= 0.0 && x + w <= 900.5 && y + h <= 620.5,
            "a list whole in the window: {:?}",
            list.rect
        );
        assert_eq!(list.rect, list.shown, "and not cut off");
    }
    pick(&mut window, "T22 … T30", "T30", 500.0);
    let sends = cody.borrow().project().routing.sends().to_vec();
    assert_eq!(
        sends.iter().map(|send| (send.from, send.to_track_id())).collect::<Vec<_>>(),
        [(TrackId(8), Some(TrackId(30)))]
    );
}

#[test]
fn a_strips_group_button_makes_a_group_of_the_selected_tracks_and_opens_it() {
    let (mut room, cody, mut window, screen) = mixing();
    let select = |tracks: Vec<TrackId>| timeline::TimelineAction::SelectTracks {
        tracks,
        how: timeline::Pick::Only,
    };
    window.in_runtime(|| screen.run_action(select(vec![KICK, SNARE]).into()));
    settle(&mut window, 100.0);
    press(&mut window, &screen, "mixer.group[track=Kick]", 200.0);
    picture(&mut window, "new-group.png");
    click(
        &mut window,
        &format!("[data-menu-item={}]", value("New group of the 2 selected tracks")),
        300.0,
    );
    let groups = cody.borrow().project().groups;
    let (id, group) = groups.all().next().expect("a group");
    assert_eq!((id.0, group.name.as_str()), (1, "Drums"));
    assert_eq!(group.members.keys().copied().collect::<Vec<_>>(), [KICK, SNARE]);
    room.pump();
    assert_eq!(room.engine.project.state().groups, groups, "and in the engine");
    // Opened again: the strip's button has its slot, its rows what it links.
    press(&mut window, &screen, "mixer.group[track=Snare]", 500.0);
    hover(&mut window, "1 Drums", 600.0);
    hover(&mut window, "Moves together", 650.0);
    picture(&mut window, "a-group.png");
    pick(&mut window, "Moves together", "Pan", 700.0);
    assert!(
        !cody
            .borrow()
            .project()
            .groups
            .get(id)
            .expect("there")
            .linked
            .contains(&group::Family::Pan),
        "pans move apart again"
    );
}

/// The routing matrix over the same song: a cell pressed sends, and the
/// window's document and the engine have it.
#[test]
fn the_routing_matrix_sends_from_a_cell() {
    let (mut room, cody, mut window, screen) = mixing();
    window.in_runtime(|| screen.run_named("command.toggle_routing_matrix"));
    let sent = mixer_view_model::sends::add(&cody.borrow().project(), SNARE, VERB);
    window.in_runtime(|| screen.run(sent.into()));
    let send = mixer_view_model::sends::out_of(&cody.borrow().project(), SNARE)[0].id;
    window.in_runtime(|| screen.run(mixer_view_model::sends::set_level(send, 0.5).into()));
    settle(&mut window, 100.0);
    let cell = format!("[data-routing-cell=\"{}:{}\"]", KICK.0, VERB.0);
    click(&mut window, &cell, 200.0);
    settle(&mut window, 300.0);
    picture(&mut window, "routing-matrix.png");
    let ends = |project: &ProjectState| {
        project
            .routing
            .sends()
            .iter()
            .map(|send| (send.from, send.to_track_id()))
            .collect::<Vec<_>>()
    };
    assert_eq!(ends(&cody.borrow().project()), [(SNARE, Some(VERB)), (KICK, Some(VERB))]);
    room.pump();
    assert_eq!(
        ends(&room.engine.project.state()),
        [(SNARE, Some(VERB)), (KICK, Some(VERB))],
        "and in the engine"
    );
}

/// The envelope manager over the same song: a ride listed under its track,
/// cleared by its button and back with undo; everything else listed, and a
/// parameter with no lane given one by its switch.
#[test]
fn the_envelope_manager_clears_a_ride_and_gives_a_send_its_lane() {
    use automation::{AutomationAction, EnvelopeId, Target as Of};
    let (_room, cody, mut window, screen) = mixing();
    let sent = mixer_view_model::sends::add(&cody.borrow().project(), SNARE, VERB);
    let ride = automation::Envelope {
        points: vec![curve::Point::new(0.0, 1.0), curve::Point::new(2.0, 0.5)],
        ..automation::Envelope::new(EnvelopeId(1), Of::Volume(KICK))
    };
    window.in_runtime(|| {
        screen.run(sent.into());
        screen.run_action(AutomationAction::AddEnvelope { envelope: ride }.into());
        screen.run_named("command.toggle_envelope_manager");
    });
    settle(&mut window, 300.0);
    picture(&mut window, "envelope-manager.png");
    let points = || cody.borrow().project().automation.get(EnvelopeId(1)).map(|lane| lane.points.len());
    assert!(window.find("[data-envelope-line=Volume]").is_some(), "the ride");
    click(&mut window, "[data-envelope-line=Volume] [data-switch=clear]", 400.0);
    assert_eq!(points(), Some(0), "cleared");
    settle(&mut window, 450.0);
    assert!(window.find("[data-envelope-line=Volume]").is_none(), "nothing automated is left");
    window.in_runtime(|| screen.run_named("command.undo"));
    settle(&mut window, 500.0);
    assert_eq!(points(), Some(2), "one undo has it back");

    click(&mut window, "[data-choice=envelopes-Everything]", 600.0);
    settle(&mut window, 650.0);
    click(&mut window, "[data-envelope-track=Snare]", 700.0);
    settle(&mut window, 750.0);
    picture(&mut window, "envelope-manager-everything.png");
    let to_verb = format!("[data-envelope-line={}] [data-switch=show]", value("Verb / Volume"));
    click(&mut window, &to_verb, 800.0);
    let song = cody.borrow().project();
    let send = mixer_view_model::sends::out_of(&song, SNARE)[0].id;
    let lane = song.automation.on(&Of::SendVolume(send).address()).expect("a lane of its own");
    assert!(lane.visible && lane.armed, "shown, and armed for a ride");
}

/// The sends to the reverb put on the faders from a send's list: a fader
/// dragged moves the send, not the track, one raised from nothing makes a
/// send, and the line over the strips puts the tracks' levels back.
#[test]
fn the_faders_are_the_sends_to_a_reverb() {
    let (mut room, cody, mut window, screen) = mixing();
    let sent = mixer_view_model::sends::add(&cody.borrow().project(), KICK, VERB);
    window.in_runtime(|| screen.run(sent.into()));
    settle(&mut window, 100.0);
    let bar = "[data-sends-on-faders=Verb]";
    let to_verb = |window: &mut Headless, at_ms: f64| {
        press(window, &screen, "mixer.sends[track=Kick]", at_ms);
        hover(window, "On the faders", at_ms + 100.0);
        pick(window, "On the faders", "Sends to Verb", at_ms + 200.0);
        settle(window, at_ms + 300.0);
        assert!(window.find(bar).is_some(), "said over the strips");
    };
    let drag = |window: &mut Headless, track: &str, by: f64, at_ms: f64| {
        let at = Target::parse(&format!("mixer.fader[track={track}]")).expect("a target");
        let (held, button) = (Held::NONE, Button::Left);
        let input = PointerInput::Press {
            at,
            held,
            button,
            clicks: 1,
        };
        let pressed = window.in_runtime(|| crate::control::point_in(&screen, input)).expect("pressed");
        let (x, y) = (pressed["at"][0].as_f64().expect("x"), pressed["at"][1].as_f64().expect("y"));
        let to = |by: f64| Target::parse(&format!("{x},{}", y + by)).expect("a point");
        for input in [
            PointerInput::Move { to: to(by), held },
            PointerInput::Release { at: Some(to(by)), held },
        ] {
            window.in_runtime(|| crate::control::point_in(&screen, input)).expect("dragged");
        }
        settle(window, at_ms);
    };
    let level = |from| mixer_view_model::faders::send(&cody.borrow().project(), VERB, from).map(|send| send.gain);
    let own = |track| cody.borrow().project().mixer.strip(track).gain;

    to_verb(&mut window, 200.0);
    drag(&mut window, "Kick", 20.0, 600.0);
    picture(&mut window, "sends-on-the-faders.png");
    let down = level(KICK).expect("a send");
    assert!(down < 1.0 && own(KICK) == 1.0, "the send turned down, not the track: {down}");
    // Back to the tracks: the kick's fader is where its own level is.
    click(&mut window, bar, 700.0);
    settle(&mut window, 800.0);
    assert!(window.find(bar).is_none());
    drag(&mut window, "Kick", 20.0, 900.0);
    assert_eq!((own(KICK), level(KICK)), (down, Some(down)), "as far down, from the same place");

    to_verb(&mut window, 1000.0);
    assert_eq!(level(SNARE), None);
    drag(&mut window, "Snare", -20.0, 1400.0);
    assert!(level(SNARE).is_some_and(|gain| gain > 0.0), "sent there now: {:?}", level(SNARE));
    assert_eq!(own(SNARE), 1.0);
    room.pump();
    assert_eq!(
        room.engine.project.state().routing,
        cody.borrow().project().routing,
        "and in the engine"
    );
}

/// The song with a send from the kick to the reverb, the kick on Latch: in
/// a window over an engine that plays when it's asked to.
fn a_send_on_latch() -> (Room, Rc<RefCell<Studio>>, Headless, Screen) {
    use automation::{AutomationAction, Mode, ModeOwner};
    let (mut room, cody, window, _screen) = mixing();
    drop(window);
    let (mut window, screen) = super::window_point::draw_with_hub(cody.clone(), "Mix", Some(room.hub.clone()));
    let sent = mixer_view_model::sends::add(&cody.borrow().project(), KICK, VERB);
    window.in_runtime(|| {
        screen.run_action(
            timeline::TimelineAction::FoldTrack {
                track: DRUMS,
                folded: false,
            }
            .into(),
        );
        screen.run(sent.into());
        let owner = ModeOwner::Track(KICK);
        screen.run_action(AutomationAction::SetTrackMode { owner, mode: Mode::Latch }.into());
    });
    room.pump();
    (room, cody, window, screen)
}

/// `action`, and half a second of the engine after it.
fn played(room: &mut Room, window: &mut Headless, screen: &Screen, action: transport::TransportAction, at_ms: f64) {
    window.in_runtime(|| screen.run_action(action.into()));
    half_a_second(room, window, screen, at_ms);
}

/// The song half a second on: it moves only while the engine renders, and
/// what's ridden follows it as the app's control loop looks.
fn half_a_second(room: &mut Room, window: &mut Headless, screen: &Screen, at_ms: f64) {
    room.engine.render_wav(24_000).expect("rendered");
    room.engine.writing_tick();
    window.in_runtime(|| screen.tick());
    room.pump();
    settle(window, at_ms);
}

/// What the engine's song has on the lane of the kick's send's level.
fn on_its_lane(room: &Room) -> Vec<f64> {
    let song = room.engine.project.state();
    let send = mixer_view_model::sends::out_of(&song, KICK)[0].id;
    let points = song
        .automation
        .on(&automation::Target::SendVolume(send).address())
        .map(|lane| lane.points.clone());
    points.unwrap_or_default().iter().map(|point| point.value).collect()
}

/// With the kick on Latch and the song playing, a level picked in its sends
/// list is written on the send's envelope, not set on the send; stopped, a
/// pick is a plain change, of the level that's heard there.
#[test]
fn a_send_level_picked_while_the_song_plays_is_written_on_its_envelope() {
    use dioxus::prelude::*;
    use transport::TransportAction;
    let (mut room, cody, mut window, screen) = a_send_on_latch();
    let send = mixer_view_model::sends::out_of(&cody.borrow().project(), KICK)[0].id;
    let level = || cody.borrow().project().routing.send(send).map(|send| send.gain);
    let pick_level = |window: &mut Headless, item: &str, at_ms: f64| {
        press(window, &screen, "mixer.sends[track=Kick]", at_ms);
        hover(window, "Level · Verb", at_ms + 50.0);
        pick(window, "Level · Verb", item, at_ms + 100.0);
        settle(window, at_ms + 150.0);
    };

    played(&mut room, &mut window, &screen, TransportAction::Play, 200.0);
    assert!(window.in_runtime(|| screen.transport.peek().playing), "it plays");
    pick_level(&mut window, "-10 dB", 400.0);
    assert_eq!(level(), Some(1.0), "the send itself isn't set");
    half_a_second(&mut room, &mut window, &screen, 600.0);
    played(&mut room, &mut window, &screen, TransportAction::Stop, 700.0);
    let values = on_its_lane(&room);
    let minus_ten = 10f64.powf(-0.5);
    assert!(
        values.iter().any(|value| (value - minus_ten).abs() < 1e-3),
        "-10 dB is on its lane: {values:?}"
    );

    // As it's heard where the song stands: the send's own times its envelope.
    let at = f64::from(window.in_runtime(|| *screen.playhead.peek()));
    pick_level(&mut window, "-3 dB", 1000.0);
    let heard = {
        use mixer_view_model::rides::{Rides, sends_heard};
        let song = cody.borrow().project();
        sends_heard(&song, &Rides::of(&song).at(at))
            .routing
            .send(send)
            .map(|send| send.gain)
    };
    assert!(
        heard.is_some_and(|gain| (gain - 10f64.powf(-0.15)).abs() < 1e-3),
        "stopped at {at}: {heard:?}, its own {:?}",
        level()
    );
    assert_ne!(level(), Some(1.0), "and the send is set");
    room.pump();
    assert_eq!(on_its_lane(&room), values, "and its lane stays as it is");
}

/// The same from the routing matrix: its cell dragged down while the song
/// plays is a ride of the send, and once stopped the cell sets the send.
#[test]
fn a_send_level_dragged_in_the_matrix_while_the_song_plays_is_written_on_its_envelope() {
    use transport::TransportAction;
    let (mut room, cody, mut window, screen) = a_send_on_latch();
    let send = mixer_view_model::sends::out_of(&cody.borrow().project(), KICK)[0].id;
    window.in_runtime(|| screen.run_named("command.toggle_routing_matrix"));
    settle(&mut window, 100.0);
    let level = || cody.borrow().project().routing.send(send).map(|send| send.gain);
    let cell = format!("[data-routing-cell=\"{}:{}\"]", KICK.0, VERB.0);
    let drag = |window: &mut Headless, at_ms: f64| {
        let (x, y) = window.middle(&cell).expect("the send's cell");
        window.down((x, y), at_ms);
        for n in 1..=4_u8 {
            window.move_to((x, y + f32::from(n) * 10.0), true, at_ms + f64::from(n) * 20.0);
        }
        window.up((x, y + 40.0), at_ms + 100.0);
        settle(window, at_ms + 150.0);
    };

    played(&mut room, &mut window, &screen, TransportAction::Play, 200.0);
    drag(&mut window, 400.0);
    assert_eq!(level(), Some(1.0), "the send itself isn't set");
    half_a_second(&mut room, &mut window, &screen, 600.0);
    played(&mut room, &mut window, &screen, TransportAction::Stop, 700.0);
    let values = on_its_lane(&room);
    assert!(values.iter().any(|value| *value < 0.9), "down on its lane: {values:?}");

    drag(&mut window, 1000.0);
    assert!(level().is_some_and(|gain| gain < 1.0), "stopped, the send is set: {:?}", level());
    room.pump();
    assert_eq!(on_its_lane(&room), values, "and its lane stays as it is");
}

#[test]
fn the_floating_meter_follows_the_effect_shown_without_a_chain_panel() {
    let (mut room, _studio, _window, _screen) = an_effects_window();
    room.pump();
    let read = |slot| crate::live::effect(&room.engine, slot).unwrap().compressors;
    assert!(read(1).is_empty(), "the EQ has no compressor meter");
    let comp = read(2);
    assert!(room.engine.strip_reduction(KICK).is_some());
    assert_eq!(comp.len(), 1);
    assert_eq!(comp[0].0, "2");
    assert!(read(1).is_empty(), "back to the EQ");
}

#[test]
fn redo_after_undo_removes_the_focused_effect() {
    let (_room, studio, mut window, screen) = mixing();
    click(&mut window, "[data-fx-add=Track(TrackId(2))]", 200.0);
    click(&mut window, "[data-menu-item=EQ]", 300.0);
    settle(&mut window, 400.0);
    let inserted = studio.borrow().project().effects.clone();
    assert!(window.find("[data-effect-window]").is_some());
    settle(&mut window, 600.0);
    for (n, shift) in [false, true].into_iter().enumerate() {
        let key = crate::keys::chord(if shift { "Z" } else { "z" }, true, false, shift, false).unwrap();
        assert!(window.in_runtime(|| screen.key(key, false, false)));
        settle(&mut window, 700.0 + n as f64 * 100.0);
        window.in_runtime(|| screen.key_up("z", false));
        assert_eq!(studio.borrow().project().effects == inserted, shift, "insert on redo");
        assert_eq!(window.find("[data-effect-window]").is_some(), shift);
    }
    assert!(window.find("[data-effect-window]").is_some());
}

#[test]
fn rack_reorders_copies_and_restores_a_mixed_bypass() {
    use effect_chains::Owner;
    let (_room, studio, mut window, screen) = an_effects_window();
    click(&mut window, "[data-float-close]", 1300.);
    settle(&mut window, 1400.);
    let rows = |track| mixer_view_model::fx_rows(&studio.borrow().project(), Owner::Track(track));
    let names = |track| rows(track).into_iter().map(|r| r.name).collect::<Vec<_>>();
    let drag = |window: &mut Headless, from, to, copy, at: f64| {
        if copy {
            window.hold(headless_window::Modifiers::ALT);
        }
        window.down(from, at);
        window.hold(headless_window::Modifiers::empty());
        window.move_to(to, true, at + 25.);
        settle(window, at + 40.);
        window.up(to, at + 100.);
        settle(window, at + 120.);
    };
    let eq = window.middle("[data-fx-slot-named=EQ]").unwrap();
    let comp = window.middle("[data-fx-slot-named=Compressor]").unwrap();
    drag(&mut window, comp, (eq.0, eq.1 - 5.), false, 1500.);
    assert_eq!(names(KICK), ["Compressor", "EQ"]);
    picture(&mut window, "rack-order.png");
    let other = window.middle("[data-fx-add=Track(TrackId(3))]").unwrap();
    drag(&mut window, eq, (other.0, eq.1), true, 1800.);
    assert_eq!(names(KICK), ["Compressor", "EQ"]);
    assert_eq!(names(SNARE), ["Compressor"]);
    picture(&mut window, "rack-copy.png");
    let (x, y, _, h) = window.find("[data-fx-slot-named=EQ]").unwrap();
    window.down((x + 6., y + h / 2.), 2100.);
    window.up((x + 6., y + h / 2.), 2140.);
    settle(&mut window, 2160.);
    let on = || rows(KICK).into_iter().map(|r| r.enabled).collect::<Vec<_>>();
    assert_eq!(on(), [true, false]);
    for (at, expected, file) in [
        (2400., [false, false], "rack-bypass.png"),
        (2900., [true, false], "rack-restore.png"),
    ] {
        press(&mut window, &screen, "mixer.fx[track=Kick]", at);
        click(&mut window, &format!("[data-menu-item={}]", value("All bypassed")), at + 160.);
        settle(&mut window, at + 260.);
        assert_eq!(on(), expected);
        picture(&mut window, file);
    }
}

/// A strip's effects list shows its way to the master: the kick's EQ drawn,
/// its compressor named and left out, and the gain of every stage, which
/// follows the fader while it's open.
#[test]
fn a_strips_way_to_the_master_is_shown_and_follows_the_mix() {
    use dioxus::prelude::WritableExt as _;
    let (mut room, studio, old, _) = an_effects_window();
    drop(old);
    room.pump();
    let (mut window, screen) = super::window_point::draw_with_hub(studio.clone(), "Mix", Some(room.hub.clone()));
    let has = |window: &mut Headless, text: &str| window.tree().elements.iter().any(|element| element.text == text);
    window.in_runtime(|| screen.sound_path.clone().set(Some(KICK)));
    settle(&mut window, 1300.);
    settle(&mut window, 1400.);
    picture(&mut window, "way-to-the-master.png");
    assert!(window.find("[data-sound-path-graph]").is_some(), "the graph");
    assert!(window.find("[data-left-out]").is_some());
    assert!(has(&mut window, "Altogether") && has(&mut window, "Master"));
    assert!(!has(&mut window, "−6.0 dB"));
    window.in_runtime(|| {
        screen.run_action(
            mixer::MixerAction::SetVolume {
                id: KICK.into(),
                gain: 0.501_187,
            }
            .into(),
        )
    });
    settle(&mut window, 1500.);
    settle(&mut window, 1600.);
    assert!(has(&mut window, "−6.0 dB"), "the fader's stage");
}

#[test]
fn strip_insert_comparison_swaps_settings_and_undoes_together() {
    use mixer::view::InsertOperation as Op;
    let (mut room, studio, old, _) = an_effects_window();
    drop(old);
    room.pump();
    let engine = room.hub.borrow().engine().clone();
    engine.render_wav(4800).unwrap();
    assert_eq!(engine.insert_costs().len(), 2);
    let (mut window, screen) = super::window_point::draw_with_hub(studio.clone(), "Mix", Some(room.hub.clone()));
    let owner = effect_chains::Owner::Track(KICK);
    let chain = || studio.borrow().project().effects.chain(owner).unwrap().clone();
    let a = chain();
    window
        .in_runtime(|| screen.run_request(crate::insert_compare::action(owner, Op::Show)))
        .unwrap();
    settle(&mut window, 1300.);
    assert!(window.find("[data-insert-total]").is_some());
    click(&mut window, "[data-store-inserts]", 1400.);
    window.in_runtime(|| {
        for block in ["1", "2"] {
            screen
                .run_request(actions::Action::Effects(effect_chains::EffectsAction {
                    owner,
                    action: signal::ChainAction::SetBlockWet {
                        layer: signal::MAIN.into(),
                        block: block.into(),
                        wet: 0.5,
                    },
                }))
                .unwrap();
        }
    });
    settle(&mut window, 1500.);
    let b = chain();
    assert_ne!(a, b);
    if let Some(path) = std::env::var_os("INSERT_PNG") {
        let p = window.pixels();
        let mut enc = png::Encoder::new(std::fs::File::create(path).unwrap(), p.width, p.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&p.rgba).unwrap();
    }
    click(&mut window, "[data-swap-inserts]", 1600.);
    assert_eq!(chain(), a);
    window
        .in_runtime(|| screen.run_request(crate::insert_compare::action(owner, Op::Swap)))
        .unwrap();
    assert_eq!(chain(), b);
    window.in_runtime(|| screen.run_action(project::HistoryAction::Undo.into()));
    assert_eq!(chain(), a);
}

#[test]
fn snapshot_window_recalls_only_ticked_kinds_in_one_undo() {
    let (_room, studio, mut window, screen) = mixing();
    let strip = || studio.borrow().project().mixer.strip(KICK);
    let version = mix_snapshot::SnapshotAction::TakeSnapshot {
        id: mix_snapshot::SnapshotId(1),
        name: "Drum balance".into(),
        scope: Some([DRUMS].into()),
        only: None,
        parent: None,
    };
    window.in_runtime(|| {
        screen.run_request(actions::Action::MixSnapshot(version)).unwrap();
        screen.run_action(
            mixer::MixerAction::SetVolume {
                id: KICK.into(),
                gain: 0.25,
            }
            .into(),
        );
        screen.run_action(mixer::MixerAction::SetPan { id: KICK.into(), pan: 0.4 }.into());
        screen.run_command(key_bindings::Command::MixVersions);
    });
    settle(&mut window, 200.);
    assert!(window.find("[data-mix-versions]").is_some());
    click(&mut window, "[data-choice=mix-part-Pan]", 300.);
    let b = strip();
    if let Some(path) = std::env::var_os("VERSIONS_PNG") {
        let p = window.pixels();
        let mut enc = png::Encoder::new(std::fs::File::create(path).unwrap(), p.width, p.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&p.rgba).unwrap();
    }
    click(&mut window, "[data-version-recall=1]", 400.);
    assert_eq!(strip().pan, b.pan);
    assert_eq!(strip().gain, 1.);
    window.press("ctrl+z", 500.);
    settle(&mut window, 520.);
    assert_eq!(strip(), b, "undo is the window's, with the panel clicked last");
    // A name being typed is the field's: M is no marker, and nothing is undone.
    click(&mut window, "[data-version-name]", 600.);
    let song = studio.borrow().project();
    window.key("m", 700.);
    settle(&mut window, 720.);
    assert_eq!(studio.borrow().project(), song);
    window.key("Escape", 800.);
    settle(&mut window, 820.);
    assert!(window.find("[data-mix-versions]").is_none());
}

/// The whole song was measured, minutes of it, for the chorus being mixed.
#[test]
fn the_loudness_of_the_part_being_mixed_is_offered_before_the_whole_songs() {
    use dioxus::prelude::WritableExt as _;
    let (_room, _studio, mut window, screen) = mixing();
    let mut open = screen.master_history;
    window.in_runtime(|| open.set(true));
    settle(&mut window, 100.);
    assert!(window.find("[data-loudness-of=Song]").is_some());
    assert!(window.find("[data-choice=loudness-of-Song]").is_none(), "nothing to choose");
    // Close the first panel before opening another. Changing the signal
    // twice in a frame would leave the original measurement mounted.
    window.in_runtime(|| open.set(false));
    settle(&mut window, 170.);
    assert!(window.find("[data-loudness-of]").is_none());
    window.in_runtime(|| {
        let range = Some(timeline::Range { start: 0.5, end: 1.5 });
        screen.run(timeline_view_model::Edit::Timeline(timeline::TimelineAction::SetTimeSelection {
            range,
        }));
    });
    settle(&mut window, 240.);
    window.in_runtime(|| open.set(true));
    settle(&mut window, 310.);
    assert!(window.find("[data-loudness-of=Selection]").is_some());
    click(&mut window, "[data-choice=loudness-of-Song]", 400.);
    settle(&mut window, 420.);
    assert!(window.find("[data-loudness-of=Song]").is_some());
}

/// Several were kept, and none said which one the mix was at; and the field
/// went from under the hand as the list grew.
#[test]
fn the_snapshot_the_mix_is_at_is_marked_and_the_name_field_stays() {
    let (_room, studio, mut window, screen) = mixing();
    let take = |id: u64, name: &str| {
        actions::Action::MixSnapshot(mix_snapshot::SnapshotAction::TakeSnapshot {
            id: mix_snapshot::SnapshotId(id),
            name: name.into(),
            scope: None,
            only: None,
            parent: None,
        })
    };
    let louder = |gain| mixer::MixerAction::SetVolume { id: KICK.into(), gain }.into();
    window.in_runtime(|| {
        screen.run_request(take(1, "Before")).unwrap();
        screen.run_command(key_bindings::Command::MixVersions);
    });
    settle(&mut window, 200.);
    assert_eq!(studio.borrow().project().at_snapshot(), Some((mix_snapshot::SnapshotId(1), true)));
    let field = window.find("[data-version-name]").expect("the name's field");
    let marked = |window: &headless_window::Headless| {
        let is = |mark: &str| window.find(&format!("[data-version-{mark}]")).is_some();
        ["here=1", "left=1", "here=2", "left=2"].map(is)
    };
    assert_eq!(marked(&window), [true, false, false, false], "as it was just kept");
    window.in_runtime(|| screen.run_action(louder(0.25)));
    settle(&mut window, 300.);
    assert_eq!(marked(&window), [false, true, false, false], "changed since");
    window.in_runtime(|| screen.run_request(take(2, "Louder")).unwrap());
    settle(&mut window, 400.);
    assert_eq!(marked(&window), [false, false, true, false]);
    assert_eq!(window.find("[data-version-name]"), Some(field), "where it was, with a row more");
    click(&mut window, "[data-version-recall=1]", 500.);
    settle(&mut window, 520.);
    assert_eq!(marked(&window), [true, false, false, false], "gone back to");
    assert_eq!(studio.borrow().project().mixer.strip(KICK).gain, 1.);
}

/// A kit edited on two mics, the second mic's clips out of place: listed in
/// the steps, put back and locked by a press each.
#[test]
fn a_kit_out_of_place_is_listed_put_back_and_locked() {
    use dioxus::prelude::WritableExt as _;
    use editing::{EditGroup, EditGroupId, EditLanes, GroupTrack, Preset};
    use item::{Item, ItemId};
    let (source, edit) = (comping::LaneId(1), comping::LaneId(2));
    let data = |placed: Option<f64>| {
        let media = ("source".to_owned(), item::KindValue::Text("mic.wav".into()));
        let placed = placed.map(|at| (editing::standing::PLACED.to_owned(), item::KindValue::Number(at)));
        std::iter::once(media).chain(placed).collect::<item::KindData>()
    };
    let clip = |track: u64, n: u64, late: f64| Item {
        lane: Some(edit),
        offset: n as f64,
        data: data(Some(0.0)),
        ..Item::new(ItemId(track * 100 + n), TrackId(track), "audio", n as f64 + late, 1.0)
    };
    let recorded = |track: u64| Item {
        lane: Some(source),
        data: data(None),
        ..Item::new(ItemId(track), TrackId(track), "audio", 0.0, 6.0)
    };
    let mut kit = EditGroup::new(EditGroupId(1), "Drums", Preset::plain());
    kit.tracks = [1, 2]
        .map(|track| GroupTrack {
            lanes: Some(EditLanes { source, edit }),
            ..GroupTrack::new(TrackId(track), [])
        })
        .to_vec();
    let items = [1, 2]
        .map(recorded)
        .into_iter()
        .chain((0..6).flat_map(|n| [clip(1, n, 0.0), clip(2, n, 0.02)]));
    let song = ProjectState::from_parts([Track::new(TrackId(1), "Kick"), Track::new(TrackId(2), "Snare")], []);
    let lanes = [1, 2].into_iter().flat_map(|track| {
        [(source, "Recorded"), (edit, "Edit")].map(|(id, name)| {
            project::ProjectAction::from(project::lanes::LaneAction {
                owner: project::lanes::Owner::Track(TrackId(track)),
                action: comping::CompingAction::AddLane {
                    lane: comping::Lane::new(id, name),
                    at: None,
                },
            })
        })
    });
    let made: Vec<_> = lanes.chain(items.map(|item| item::ItemAction::AddItem { item }.into())).collect();
    let mut song = song.apply_all(&made).expect("the kit");
    song.editing = editing::Editing::from_groups([kit]);
    let (mut room, studio, mut window, screen) = shown_over(song, (1280, 800), "Edit");
    studio.borrow_mut().set_recorder(room.engine.clone());
    window.in_runtime(|| {
        let mut steps = screen.status.steps_open;
        steps.set(true);
    });
    settle(&mut window, 200.);
    let there = |window: &headless_window::Headless, what: &str| window.find(&format!("[data-testid={what}]")).is_some();
    assert!(there(&window, "kit-1") && there(&window, "kit-moved-1-0") && !there(&window, "kit-moved-1-1"));
    if let Some(folder) = std::env::var_os("STUDIO_SHOTS") {
        let to = std::path::Path::new(&folder).join("kits.png");
        headless_window::write_png(&to, &window.pixels()).expect("a picture");
    }
    let clip_at = || studio.borrow().project().items.get(ItemId(203)).map(|item| item.position);
    // The engine works it out on a thread of its own; answers come between frames.
    let mut until = |window: &mut headless_window::Headless, from: f64, what: &str, done: &dyn Fn(&headless_window::Headless) -> bool| {
        let mut at = from;
        for _ in 0..500 {
            if done(window) {
                return settle(window, at);
            }
            std::thread::park_timeout(std::time::Duration::from_millis(5));
            room.pump();
            at += 20.;
            window.in_runtime(|| screen.tick());
            settle(window, at);
        }
        panic!("{what}");
    };
    click(&mut window, "[data-testid=kit-back-1-0]", 250.);
    until(&mut window, 400., "put back", &|window| {
        clip_at() == Some(3.0) && there(window, "kit-1") && !there(window, "kit-moved-1-0")
    });
    let locked = |n: u64| {
        studio
            .borrow()
            .project()
            .tracks
            .get(TrackId(n))
            .is_some_and(|track| track.edit_locked)
    };
    click(&mut window, "[data-testid=kit-lock-1]", 20_000.);
    until(&mut window, 20_100., "locked", &|_| locked(1) && locked(2));
}

/// What was opened over the panels goes first, wherever the focus is: what's
/// picked under it stays picked.
#[test]
fn escape_puts_away_the_snapshots_and_the_steps_before_whats_picked() {
    use dioxus::prelude::WritableExt as _;
    let (_room, _studio, mut window, screen) = mixing();
    window.in_runtime(|| {
        screen.run_command(key_bindings::Command::MixVersions);
        let mut steps = screen.status.steps_open;
        steps.set(true);
    });
    settle(&mut window, 100.);
    let there = |window: &headless_window::Headless| ["[data-mix-versions]", "[data-testid=steps]"].map(|list| window.find(list).is_some());
    assert_eq!(there(&window), [true, true]);
    let escape = || crate::keys::chord("Escape", false, false, false, false).expect("a key");
    for (at, left) in [(200., [false, true]), (300., [false, false])] {
        assert!(window.in_runtime(|| screen.key(escape(), false, false)));
        settle(&mut window, at);
        assert_eq!(there(&window), left);
    }
}

#[test]
fn the_effect_window_offers_scale_presets_and_comparison_on_the_current_insert() {
    let (_room, _studio, mut window, _screen) = an_effects_window();
    windows_own_bar(&mut window, 1300.);
    click(&mut window, "[data-panel-size]", 1900.);
    settle(&mut window, 1950.);
    assert!(window.find("[data-panel-size=true]").is_some());
    click(&mut window, "[data-panel-size]", 2000.);
    click(&mut window, "[data-effect-presets]", 2150.);
    settle(&mut window, 2200.);
    assert!(window.find("[data-preset-name]").is_some());
    window.key("Escape", 2300.);
    settle(&mut window, 2350.);
    assert!(window.find("[data-preset-name]").is_none());
    click(&mut window, "[data-effect-compare]", 2500.);
    settle(&mut window, 2550.);
    click(&mut window, "[data-effect-after]", 2700.);
    settle(&mut window, 2750.);
    assert!(window.find("[data-effect-window=2]").is_some());
    assert!(window.find("[data-effect-compare=false]").is_some());
    assert!(window.find("[data-panel-size=false]").is_some());
}

#[test]
fn a_floating_compressor_takes_a_typed_value_from_its_readout() {
    let (_room, studio, mut window, _screen) = an_effects_window();
    windows_own_bar(&mut window, 1200.);
    click(&mut window, "[data-effect-after]", 1800.);
    settle(&mut window, 1850.);
    let at = on_the_face(&window, "comp/attack");
    window.down(at, 2800.);
    settle(&mut window, 2820.);
    window.up(at, 2900.);
    settle(&mut window, 2920.);
    click(&mut window, "[data-readout=comp/attack]", 3000.);
    settle(&mut window, 3050.);
    click(&mut window, "[data-value-entry]", 3150.);
    for (i, key) in ["3", "4", "Enter"].into_iter().enumerate() {
        window.key(key, 3300. + 90. * i as f64);
        settle(&mut window, 3320. + 90. * i as f64);
    }
    let song = studio.borrow();
    let attack = song.project().effects.block(2).unwrap().2.params.get("attack").copied();
    assert_eq!(attack, Some(34.));
}

/// An effect's window clips what it holds, and its list of sources lies over
/// it: the wheel brings the later ones, each is picked with the mouse, and a
/// press beside the list closes it.
#[test]
fn an_effects_key_is_picked_from_its_list_with_the_mouse() {
    let tracks = (1..=14).map(|n| Track::new(TrackId(n), format!("Input-{n}")));
    let (_room, person, mut window, _screen) = mixing_over(ProjectState::from_parts(tracks, []), (1600, 1100));
    click(&mut window, "[data-fx-add=Track(TrackId(1))]", 200.0);
    click(&mut window, "[data-menu-item=Compressor]", 300.0);
    settle(&mut window, 400.0);
    windows_own_bar(&mut window, 500.0);
    settle(&mut window, 1_100.0);
    let key = || mixer_view_model::key_title(&person.borrow().project(), 1);
    assert_eq!(key().as_deref(), Some("Key from"), "nothing keys it yet");

    click(&mut window, "[data-key-from]", 1_200.0);
    settle(&mut window, 1_250.0);
    let button = window.find("[data-key-from]").expect("the button");
    let list = window.find("[data-key-list]").expect("the list is open");
    assert!(
        (list.0 - button.0).abs() < 2.0 && (list.1 - button.1 - 30.0).abs() < 2.0,
        "under its button: {list:?}, {button:?}"
    );
    let row = |window: &Headless, name: &str| window.middle(&format!("[data-key-row={name}]"));
    let first = row(&window, "Input-6").expect("listed");
    window.wheel(first, 3.0, 1_400.0);
    settle(&mut window, 1_420.0);
    let turned = row(&window, "Input-6");
    assert!(
        turned.is_none_or(|at| at.1 < first.1 - 20.0),
        "the wheel moves the list: {first:?}, {turned:?}"
    );

    // A row that is in sight now.
    let seen = (2..=14)
        .map(|n| format!("Input-{n}"))
        .find(|name| row(&window, name).is_some_and(|at| at.1 > list.1 + 90.0))
        .expect("a row in sight");
    click(&mut window, &format!("[data-key-row={seen}]"), 1_600.0);
    settle(&mut window, 1_700.0);
    assert_eq!(key(), Some(format!("Key from: {seen}")));
    assert!(window.find("[data-key-list]").is_none(), "picked: the list is gone");

    // Open again, a press beside it closes it and changes nothing.
    click(&mut window, "[data-key-from]", 1_900.0);
    settle(&mut window, 1_950.0);
    let list = window.find("[data-key-list]").expect("open again");
    let beside = (list.0 + list.2 + 60.0, list.1 + 60.0);
    window.down(beside, 2_100.0);
    window.up(beside, 2_130.0);
    settle(&mut window, 2_150.0);
    assert!(window.find("[data-key-list]").is_none(), "a press beside it closes it");
    assert_eq!(key(), Some(format!("Key from: {seen}")));
}

#[test]
fn strip_meter_points_on_phone_and_desktop() {
    for (size, file) in [((402, 874), "a59-meter-phone.png"), ((1440, 900), "a59-meter.png")] {
        let song = ProjectState::from_parts([Track::new(DRUMS, "Drums"), Track::new(VERB, "Verb")], []);
        let (_room, _studio, mut window, screen) = mixing_over(song, size);
        let input = PointerInput::Press {
            at: Target::parse("mixer.name[track=Drums]").unwrap(),
            held: Held::NONE,
            button: Button::Right,
            clicks: 1,
        };
        window.in_runtime(|| crate::control::point_in(&screen, input)).unwrap();
        settle(&mut window, 200.);
        hover(&mut window, "Gain stage", 400.);
        pick(&mut window, "Gain stage", "Live meter…", 500.);
        settle(&mut window, 600.);
        assert!(window.find("[data-meter-gr]").is_none());
        for (i, place) in ["input", "pre", "post"].into_iter().enumerate() {
            let time = 700. + i as f64 * 100.;
            click(&mut window, &format!("[data-meter-point={place}]"), time);
            settle(&mut window, time + 50.);
            assert!(window.find(&format!("[data-meter-showing={place}]")).is_some());
        }
        picture(&mut window, file);
        click(&mut window, "[data-meter-close]", 1100.);
        settle(&mut window, 1200.);
        assert!(window.find("[data-meter-showing]").is_none());
    }
}

#[test]
fn a_strip_offers_the_loudest_three_seconds_on_phone_and_desktop() {
    for (size, file) in [((402, 874), "a66-stage-phone.png"), ((1440, 900), "a66-stage.png")] {
        let song = ProjectState::from_parts([Track::new(DRUMS, "Drums"), Track::new(VERB, "Verb")], []);
        let (_room, _studio, mut window, screen) = mixing_over(song, size);
        let input = PointerInput::Press {
            at: Target::parse("mixer.name[track=Drums]").unwrap(),
            held: Held::NONE,
            button: Button::Right,
            clicks: 1,
        };
        window.in_runtime(|| crate::control::point_in(&screen, input)).unwrap();
        settle(&mut window, 200.);
        hover(&mut window, "Gain stage", 400.);
        picture(&mut window, file);
        let label = value("Loudest 3 s to -23 LUFS…");
        assert!(window.find(&format!("[data-menu-item={label}]")).is_some());
    }
}

#[test]
fn render_stems_from_the_mixer() {
    use dioxus::prelude::ReadableExt as _;
    let (_room, _studio, mut window, screen) = mixing();
    window.in_runtime(|| {
        screen.run_action(
            timeline::TimelineAction::SelectTracks {
                tracks: vec![DRUMS, VERB],
                how: timeline::Pick::Only,
            }
            .into(),
        )
    });
    settle(&mut window, 100.);
    let input = PointerInput::Press {
        at: Target::parse("mixer.name[track=Drums]").unwrap(),
        held: Held::NONE,
        button: Button::Right,
        clicks: 1,
    };
    window.in_runtime(|| crate::control::point_in(&screen, input)).unwrap();
    settle(&mut window, 200.);
    let selector = format!("[data-menu-item={}]", value("Render stems…"));
    assert!(window.find(&selector).is_some(), "render stems is on the strip");
    click(&mut window, &selector, 400.);
    settle(&mut window, 600.);
    picture(&mut window, "a66-stems.png");
    assert!(screen.render_sheet.peek().open);
    assert!(window.find("[data-render-picked]").is_some());
    assert_eq!(screen.render_sheet.peek().stems.as_deref(), Some([DRUMS, VERB].as_slice()));
    assert!(screen.render_sheet.peek().opened().stems.is_none());
}

#[test]
fn send_pan_writes_from_both_the_strip_and_the_matrix() {
    use transport::TransportAction;
    for matrix in [false, true] {
        let (mut room, studio, mut window, screen) = a_send_on_latch();
        let send = mixer_view_model::sends::out_of(&studio.borrow().project(), KICK)[0].id;
        if matrix {
            window.in_runtime(|| screen.run_named("command.toggle_routing_matrix"));
            settle(&mut window, 100.);
        }
        played(&mut room, &mut window, &screen, TransportAction::Play, 200.);
        if matrix {
            let cell = format!("[data-routing-cell=\"{}:{}\"]", KICK.0, VERB.0);
            click(&mut window, &cell, 400.);
        } else {
            press(&mut window, &screen, "mixer.sends[track=Kick]", 400.);
            hover(&mut window, "Verb  0.0", 450.);
        }
        hover(&mut window, "Pan", 500.);
        pick(&mut window, "Pan", "50 left", 550.);
        half_a_second(&mut room, &mut window, &screen, 600.);
        played(&mut room, &mut window, &screen, TransportAction::Stop, 700.);
        let song = room.engine.project.state();
        let lane = song
            .automation
            .on(&automation::Target::SendPan(send).address())
            .expect("send pan written");
        assert!(lane.points.iter().any(|p| p.value == -0.5));
        assert_eq!(song.routing.send(send).unwrap().pan, 0.);
    }
}

#[test]
fn mute_and_width_write_from_the_strip() {
    use transport::TransportAction;
    let (mut room, _, mut window, screen) = a_send_on_latch();
    played(&mut room, &mut window, &screen, TransportAction::Play, 200.);
    press(&mut window, &screen, "mixer.mute[track=Kick]", 400.);
    window.in_runtime(|| {
        screen.run(
            project::ProjectAction::Mixer(mixer::MixerAction::SetWidth {
                id: mixer::StripId::Track(KICK),
                width: 0.5,
            })
            .into(),
        )
    });
    half_a_second(&mut room, &mut window, &screen, 600.);
    picture(&mut window, "a66-held.png");
    press(&mut window, &screen, "mixer.mute[track=Kick]", 700.);
    half_a_second(&mut room, &mut window, &screen, 850.);
    played(&mut room, &mut window, &screen, TransportAction::Stop, 1000.);
    picture(&mut window, "a66-released.png");
    let song = room.engine.project.state();
    for (target, value) in [(automation::Target::Mute(KICK), 1.), (automation::Target::Width(KICK), 0.5)] {
        let lane = song.automation.on(&target.address()).expect("strip ride written");
        assert!(lane.points.iter().any(|p| p.value == value));
        if value == 1. {
            assert!(
                lane.points.iter().any(|p| p.at >= 1. && p.value == 0.),
                "second press: {:?}",
                lane.points
            );
        }
    }
}

#[test]
fn recall_keeps_a_protected_child_and_its_automation() {
    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    let (_room, studio, mut window, screen) = mixing();
    let lane = EnvelopeId(1);
    window.in_runtime(|| {
        screen.run_action(
            AutomationAction::AddEnvelope {
                envelope: Envelope {
                    points: vec![curve::Point::new(0., 0.6)],
                    ..Envelope::new(lane, Target::Volume(KICK))
                },
            }
            .into(),
        );
        screen
            .run_request(actions::Action::MixSnapshot(mix_snapshot::SnapshotAction::TakeSnapshot {
                id: mix_snapshot::SnapshotId(1),
                name: "First".into(),
                scope: None,
                only: None,
                parent: None,
            }))
            .unwrap();
        for track in [KICK, SNARE] {
            screen.run_action(
                mixer::MixerAction::SetVolume {
                    id: track.into(),
                    gain: 0.25,
                }
                .into(),
            );
        }
        screen.run_action(
            AutomationAction::WritePoints {
                id: lane,
                points: vec![curve::Point::new(0., 0.8)],
            }
            .into(),
        );
        screen.run_action(
            timeline::TimelineAction::SelectTracks {
                tracks: vec![KICK],
                how: timeline::Pick::Only,
            }
            .into(),
        );
        screen.run_command(key_bindings::Command::MixVersions);
    });
    settle(&mut window, 200.);
    click(&mut window, "[data-protect-selected]", 300.);
    settle(&mut window, 350.);
    assert!(window.find("[data-version-diff=1]").is_some());
    picture(&mut window, "a66-safe.png");
    click(&mut window, "[data-version-recall=1]", 400.);
    let song = studio.borrow().project();
    assert_eq!(song.mixer.strip(SNARE).gain, 1.);
    assert_eq!(song.mixer.strip(KICK).gain, 0.25);
    assert_eq!(song.automation.get(lane).unwrap().points[0].value, 0.8);
    assert!(
        song.snapshots.is_safe(KICK.into(), mix_snapshot::Category::Volume),
        "kept with the song"
    );

    // Written over a stretch of time: only offered with one selected.
    assert!(window.find("[data-version-write=1]").is_none());
    click(&mut window, "[data-clear-protection]", 500.);
    assert_eq!(studio.borrow().project().snapshots.safes(), []);
    window.in_runtime(|| {
        screen.run_action(
            timeline::TimelineAction::SetTimeSelection {
                range: Some(timeline::Range { start: 1., end: 2. }),
            }
            .into(),
        );
    });
    settle(&mut window, 600.);
    click(&mut window, "[data-version-write=1]", 700.);
    let song = studio.borrow().project();
    let ride = song.automation.get(lane).unwrap();
    assert_eq!([0.5, 2.5].map(|at| ride.value_at(at).unwrap()), [0.8, 0.8]);
    assert_eq!(ride.value_at(1.5).unwrap(), 4., "heard at 1 over a fader at 0.25");
}

#[test]
fn a_protected_strip_and_the_snapshots_fit_a_phone() {
    let song = ProjectState::from_parts([Track::new(DRUMS, "Drums"), Track::new(VERB, "Verb")], []);
    let (_room, studio, mut window, screen) = mixing_over(song, (402, 874));
    window.in_runtime(|| {
        for action in [
            mix_snapshot::SnapshotAction::TakeSnapshot {
                id: mix_snapshot::SnapshotId(1),
                name: "First".into(),
                scope: None,
                only: None,
                parent: None,
            },
            mix_snapshot::SnapshotAction::SetRecallSafe {
                strips: [DRUMS.into()].into(),
                only: [mix_snapshot::Category::Volume].into(),
            },
        ] {
            screen.run_request(actions::Action::MixSnapshot(action)).unwrap();
        }
    });
    settle(&mut window, 200.);
    picture(&mut window, "a66-safe-strip-phone.png");
    window.in_runtime(|| screen.run_command(key_bindings::Command::MixVersions));
    settle(&mut window, 400.);
    picture(&mut window, "a66-safe-phone.png");
    for button in [
        "[data-choice=mix-part-Automation]",
        "[data-protect-selected]",
        "[data-clear-protection]",
        "[data-version-recall=1]",
    ] {
        let (x, _, w, _) = window.find(button).unwrap_or_else(|| panic!("{button} is there"));
        assert!(x >= 0. && x + w <= 402., "{button} is on the screen");
    }
    click(&mut window, "[data-clear-protection]", 500.);
    assert_eq!(studio.borrow().project().snapshots.safes(), []);
}

#[test]
fn mixer_layout_pins_a_bus_outside_the_bank() {
    let (_room, _studio, mut window, screen) = mixing();
    click(&mut window, "[data-mixer-layout]", 200.);
    click(&mut window, "[data-strip-width=wide]", 400.);
    click(&mut window, "[data-toggle-rack]", 600.);
    click(&mut window, "[data-pin=1]", 800.);
    settle(&mut window, 900.);
    picture(&mut window, "layout.png");
    assert!(window.find("[data-pinned=1]").is_some());

    let recall = |window: &mut Headless, name: &str, at| {
        window.in_runtime(|| {
            screen.run_action(
                workspace::WorkspaceAction::RecallScreenset {
                    screenset: workspace::ScreensetRef::Name(name.into()),
                }
                .into(),
            )
        });
        settle(window, at);
    };
    recall(&mut window, "Edit", 1100.);
    assert!(window.find("[data-pinned=1]").is_none());
    recall(&mut window, "Mix", 1300.);
    assert!(window.find("[data-pinned=1]").is_some());
}

fn shared_drag(check_presence: bool) {
    let (mut room, first, mut window, screen) = mixing();
    let other = room.join(2, "Desk B");
    room.pump();
    let held = Held::NONE;
    let press = PointerInput::Press {
        at: Target::parse("mixer.fader[track=Kick]").unwrap(),
        held,
        button: Button::Left,
        clicks: 1,
    };
    let start = window.in_runtime(|| crate::control::point_in(&screen, press)).unwrap();
    let x = start["at"][0].as_f64().unwrap();
    let y = start["at"][1].as_f64().unwrap();
    let to = |dy: f64| Target::parse(&format!("{x},{}", y + dy)).unwrap();
    let gain = || other.borrow().project().mixer.strip(KICK).gain;
    let previous = gain();
    let mut values = vec![];
    for dy in [20., 40.] {
        window
            .in_runtime(|| crate::control::point_in(&screen, PointerInput::Move { to: to(dy), held }))
            .unwrap();
        room.now_ms += 200.0;
        first.borrow_mut().send_presence(room.now_ms);
        room.pump();
        assert_eq!(gain(), previous);
        let presence = other.borrow().others()[0].presence.clone();
        values.push(serde_json::to_value(presence).unwrap()["mixer"].clone());
    }
    if check_presence {
        assert_ne!(values[0], values[1], "the other desk sees the fader move");
        let author = first.borrow().who().author;
        let session = other.borrow().session();
        let hand = &session.device(author).unwrap().presence.mixer[0];
        assert_eq!(
            hand.address,
            parameters::Address::new(parameters::Holder::Track(KICK.0), parameters::strip::VOLUME)
        );
        assert!(hand.held.is_some());
        assert!(
            session
                .apply(author, &session::SessionAction::Leave)
                .unwrap()
                .device(author)
                .is_none()
        );
        assert!(
            session
                .expire(room.now_ms + session::PRESENCE_TIMEOUT_MS + 1.)
                .device(author)
                .is_none()
        );
        let (mut peer, desk) = drawn((1080, 800), other.clone(), "Mix");
        peer.in_runtime(|| {
            desk.run_action(
                timeline::TimelineAction::FoldTrack {
                    track: DRUMS,
                    folded: false,
                }
                .into(),
            );
            desk.redraw();
        });
        settle(&mut peer, 100.);
        picture(&mut peer, "peer-hand.png");
        let at = where_is(&mut peer, &desk, "mixer.fader[track=Kick]");
        peer.down(at, 200.);
        peer.move_to((at.0, at.1 - 22.), true, 250.);
        peer.up((at.0, at.1 - 22.), 300.);
        settle(&mut peer, 350.);
        assert_eq!(gain(), previous);
        assert!(peer.in_runtime(|| {
            (desk.refused)()
                .as_ref()
                .is_some_and(|message| message.contains(&first.borrow().who().name))
        }));
    }
    window
        .in_runtime(|| crate::control::point_in(&screen, PointerInput::Release { at: Some(to(40.)), held }))
        .unwrap();
    room.now_ms += 200.0;
    first.borrow_mut().send_presence(room.now_ms);
    room.pump();
    assert!(other.borrow().others()[0].presence.mixer.is_empty());
    assert_ne!(gain(), previous);
    assert_eq!(gain(), first.borrow().project().mixer.strip(KICK).gain);
    super::common::run(&first, project::HistoryAction::Undo).unwrap();
    room.pump();
    assert_eq!(gain(), previous);
    assert!(super::common::run(&first, project::HistoryAction::Undo).is_err());
}

#[test]
fn two_desks_see_one_edit_on_release() {
    shared_drag(false)
}

#[test]
fn two_desks_see_the_live_fader() {
    shared_drag(true)
}

/// What `from` has open said to everyone and drawn in `window`, as the
/// frame loop does a few times a second.
fn heard(room: &mut Room, from: &Rc<RefCell<Studio>>, window: &mut Headless, screen: &Screen, at_ms: f64) {
    room.now_ms += 1_000.0;
    from.borrow_mut().send_presence(room.now_ms);
    room.pump();
    window.in_runtime(|| screen.redraw());
    settle(window, at_ms);
}

/// An effect's window open says so to the others, and an effect someone
/// else has open wears their tag on its row.
#[test]
fn an_effect_open_on_another_computer_is_tagged_with_who() {
    let (mut room, cody, mut window, screen) = an_effects_window();
    window.in_runtime(|| screen.say_open());
    let open = |block| vec![session::Open::Effect { block }];
    assert_eq!(cody.borrow().presence().open, open(1), "Cody's EQ");
    let ana = room.join(2, "Ana");
    room.pump();
    assert!(window.find("[data-here]").is_none());
    let mut says = |open, at| {
        ana.borrow_mut().show_open(open);
        heard(&mut room, &ana, &mut window, &screen, at);
        let row = window.find("[data-fx-slot-named=Compressor]").expect("its row");
        if window.find("[data-here]").is_some() {
            picture(&mut window, "effect-open-elsewhere.png");
        }
        window.find("[data-here=Ana]").map(|tag| (tag, row))
    };
    let (tag, row) = says(open(2), 1_500.0).expect("Ana's tag");
    assert!(
        tag.1 >= row.1 && tag.1 + tag.3 <= row.1 + row.3,
        "on the compressor's row: {tag:?} in {row:?}"
    );
    assert!(tag.0 >= row.0 && tag.0 + tag.2 <= row.0 + row.2, "inside it: {tag:?} in {row:?}");
    assert_eq!(says(Vec::new(), 1_800.0), None, "she closed it");
}

/// The clip picked in the cue editor is said to the others, and theirs is
/// tagged with who on its row.
#[test]
fn a_clip_picked_on_another_computer_is_tagged_with_who() {
    use lighting_item::{Clip, ClipContent, ClipId, Edit, Lane, LaneId, LightingItem};
    let content = ClipContent::Cue {
        list: show::CueListId(1),
        cue: show::CueId(1),
    };
    let mut lights = LightingItem {
        lanes: vec![Lane::new(LaneId(1), "Wash")],
        clips: Default::default(),
    };
    for (id, at) in [(1, 0.0), (2, 8.0)] {
        let clip = Clip::new(ClipId(id), LaneId(1), at, 8.0, content.clone());
        lights = lights.apply(&Edit::AddClip { clip }).expect("a clip");
    }
    let item = item::ItemId(1);
    let song = ProjectState::from_parts([Track::new(KICK, "Wash")], [lights.item(item, KICK, 0.0, 12.0)]);
    let (mut room, cody, mut window, screen) = shown_over(song, (1280, 800), "Ignition");
    let ana = room.join(2, "Ana");
    room.pump();
    ana.borrow_mut().show_open(vec![session::Open::Clip { item, clip: 2 }]);
    heard(&mut room, &ana, &mut window, &screen, 300.0);
    assert!(window.find("[data-here=Ana]").is_some(), "Ana's tag");
    picture(&mut window, "clip-open-elsewhere.png");
    assert_eq!(cody.borrow().presence().open, []);
    click(&mut window, "[data-clip-row]", 600.0);
    window.in_runtime(|| screen.say_open());
    assert!(
        matches!(cody.borrow().presence().open[..], [session::Open::Clip { item: of, .. }] if of == item),
        "Cody's own, said"
    );
}
