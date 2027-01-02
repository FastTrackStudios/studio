//! The status bar at the window's foot, at a laptop's width, a desk's and a
//! narrow one's: what's wrong is said whole before the last step has any
//! room, and the readings at its right stay where they are.

use dioxus::prelude::*;
use headless_window::Headless;
use project::ProjectState;
use project_file::{CameBack, When};
use track::{Track, TrackId};

use super::common::{Room, engine};
use super::strip_lists::shown_over;
use super::window_point::draw_with_hub;
use crate::{
    effects_not_running::NotRunning,
    screen::Screen,
    steps::{By, Line, Shown},
};

const LAPTOP: (u32, u32) = (1280, 800);
const DESK: (u32, u32) = (2560, 1440);
const NARROW: (u32, u32) = (1100, 800);

type Rect = (f32, f32, f32, f32);

fn opened(size: (u32, u32)) -> (Room, Headless, Screen) {
    let song = ProjectState::from_parts([Track::new(TrackId(1), "Drums")], []);
    let (room, _cody, mut window, screen) = shown_over(song, size, "Edit");
    window.in_runtime(|| screen.status.show_device(9, 2, None));
    rested(&mut window, 100.0);
    (room, window, screen)
}

fn rested(window: &mut Headless, at_ms: f64) {
    window.settle(at_ms);
    let _ = window.pixels();
    window.settle(at_ms + 16.0);
}

fn shows(window: &Headless, name: &str) -> bool {
    window.find(&format!("[data-testid={name}]")).is_some()
}

fn at(window: &Headless, name: &str) -> Rect {
    window
        .find(&format!("[data-testid={name}]"))
        .unwrap_or_else(|| panic!("{name} is drawn"))
}

/// Whether `left` ends before `right` begins.
fn before(left: Rect, right: Rect) -> bool {
    left.0 + left.2 <= right.0 + 0.5
}

fn last_step(screen: &Screen, by: By, words: &str) {
    let mut steps = screen.status.steps;
    let line = Line {
        by,
        agent: None,
        words: words.to_owned(),
        at: 0,
        undone: false,
        slid: false,
    };
    steps.set(Shown { lines: vec![line], now: 0 });
}

fn six_effects_off(screen: &Screen) {
    let mut off = screen.effects_not_running;
    off.set(vec![NotRunning {
        name: "EQ".into(),
        why: "Offline".into(),
        on: vec!["Drums".into(); 6],
    }]);
}

#[test]
fn a_notice_stands_whole_at_the_left_however_long_the_last_step() {
    for size in [LAPTOP, DESK] {
        let (_room, mut window, screen) = opened(size);
        let readings = at(&window, "status-readings");
        window.in_runtime(|| six_effects_off(&screen));
        let long = "Drums: volume 0.0 dB, ".repeat(30);
        let notices = [(200.0, "Drums: muted"), (300.0, long.as_str())].map(|(at_ms, words)| {
            window.in_runtime(|| last_step(&screen, By::You, words));
            rested(&mut window, at_ms);
            let [press, notices, ready, step] =
                ["status-toggle", "status-notices", "status-ready", "last-step"].map(|name| at(&window, name));
            let whole = notices.0 >= press.0 && notices.0 + notices.2 <= press.0 + press.2;
            assert!(whole, "{size:?}: {notices:?} in {press:?}");
            assert!(before(notices, ready) && before(press, step) && before(step, readings), "{size:?}");
            assert_eq!(at(&window, "status-readings"), readings, "{size:?}");
            notices
        });
        assert_eq!(notices[0], notices[1], "{size:?}");
    }
}

/// With no room for everything the last step goes first, then "Ready", and
/// only then is a notice cut.
#[test]
fn the_last_step_gives_way_first_and_nothing_moves_the_readings() {
    let (_room, mut window, screen) = opened(LAPTOP);
    let still = ["status-bar", "status-readings"];
    let were = still.map(|name| at(&window, name));
    let (mut refused, mut said) = (screen.refused, screen.status.came_back.said);
    window.in_runtime(|| {
        last_step(&screen, By::Agent, &"Drums: volume 0.0 dB, ".repeat(30));
        refused.set(Some("Stop recording first".into()));
        said.set(Some(CameBack {
            unsaved: Some(When(0)),
            ..CameBack::default()
        }));
    });
    rested(&mut window, 200.0);
    assert!(shows(&window, "status-ready"));
    assert_eq!(still.map(|name| at(&window, name)), were);
    window.in_runtime(|| refused.set(Some("Stop recording first. ".repeat(30))));
    rested(&mut window, 300.0);
    assert!(!shows(&window, "status-ready"));
    assert_eq!(still.map(|name| at(&window, name)), were);
    // The agent's Undo and the way back keep their places all the same.
    let [undo, back] = ["undo-agents-step", "came-back"].map(|name| at(&window, name));
    assert!(before(undo, back) && before(back, were[1]), "{undo:?} {back:?}");
}

#[test]
fn a_narrow_window_still_says_saved_and_leaves_the_device_to_the_list() {
    for (size, device) in [(LAPTOP, true), (NARROW, false)] {
        let (_room, window, _screen) = opened(size);
        let said = |text: &str| {
            let tree = window.tree();
            let mut readings = tree.elements.iter().filter(|element| element.attr("data-warns").is_some());
            readings.any(|reading| reading.text == text && reading.shown.2 > 0.0)
        };
        let now = ["Saved", "CPU 9%", "2 dropouts"].map(said);
        assert_eq!(now, [true, device, device], "{size:?}");
    }
}

#[test]
fn a_standstill_is_said_in_the_bar_and_is_the_first_thing_in_the_list_a_press_opens() {
    let (_room, mut window, screen) = opened(LAPTOP);
    let line = "Sound is standing still: waiting for Compressor on Drums";
    let mut standstill = screen.status.standstill;
    window.in_runtime(|| standstill.set(Some(line.into())));
    rested(&mut window, 200.0);
    assert!(shows(&window, "status-notices") && !shows(&window, "status-list"));
    let at = window.middle("[data-testid=status-notices]").expect("it's said");
    window.down(at, 220.0);
    window.up(at, 240.0);
    rested(&mut window, 260.0);
    assert!(window.find("[data-testid=status-list] [data-testid=sound-standstill]").is_some());
    let status = window.in_runtime(|| crate::status::describe(&screen));
    assert_eq!(status["notices"]["urgent"], serde_json::json!([line]));
    window.in_runtime(|| standstill.set(None));
    rested(&mut window, 300.0);
    assert!(!shows(&window, "sound-standstill"));
}

#[test]
fn a_refusal_says_why_before_what_was_wrong_already() {
    let (_room, mut window, screen) = opened(LAPTOP);
    let mut refused = screen.refused;
    window.in_runtime(|| {
        six_effects_off(&screen);
        refused.set(Some("Stop recording first".into()));
    });
    rested(&mut window, 200.0);
    let status = window.in_runtime(|| crate::status::describe(&screen));
    assert_eq!(
        status["notices"]["other"],
        serde_json::json!(["Stop recording first", "6 effects off"])
    );
}

/// Its button was the bar's one bright thing, and throws work away.
#[test]
fn the_way_back_to_the_saved_file_is_no_brighter_than_the_bar() {
    let (_room, mut window, screen) = opened(LAPTOP);
    let mut said = screen.status.came_back.said;
    window.in_runtime(|| {
        said.set(Some(CameBack {
            unsaved: Some(When(0)),
            ..CameBack::default()
        }));
    });
    rested(&mut window, 200.0);
    let picture = window.pixels();
    let (left, top, _, height) = at(&window, "came-back-go");
    let pixel = |x: f32| {
        let at = ((top + height / 2.0) as usize * picture.width as usize + x as usize) * 4;
        picture.rgba[at..at + 4].to_vec()
    };
    // Between its edge and its first letter, and beside it.
    assert_eq!(pixel(left + 4.0), pixel(left - 4.0));
}

#[test]
fn a_dropout_stands_out_for_a_minute_in_the_bar_and_the_icon() {
    let mut room = Room::new(engine(), 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let (mut window, screen) = draw_with_hub(cody, "Edit", Some(room.hub.clone()));
    window.in_runtime(|| screen.status.show_dropouts(2, 0));
    for (count, now, amber) in [(2, 100, false), (3, 110, true), (3, 169, true), (3, 170, false)] {
        window.in_runtime(|| screen.status.show_dropouts(count, now));
        rested(&mut window, now as f64 * 1_000.0);
        assert_eq!(window.find("[data-warns=true]").is_some(), amber, "{count} at {now} s");
        assert_eq!(window.in_runtime(|| screen.status_now().dropping), amber, "{count} at {now} s");
    }
}

#[test]
fn listening_is_switched_on_from_the_list_and_said_in_the_bar() {
    use jobs::Jobs as _;
    let mut room = Room::new(engine(), 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let (mut window, screen) = draw_with_hub(cody, "Edit", Some(room.hub.clone()));
    rested(&mut window, 100.0);
    let engine = room.hub.borrow().engine().clone();
    let press = |window: &mut Headless, name: &str, at_ms: f64| {
        let at = window.middle(&format!("[data-testid={name}]")).expect("it's there");
        window.down(at, at_ms);
        window.up(at, at_ms + 20.0);
        rested(window, at_ms + 400.0);
        window.in_runtime(|| screen.status.sample(&screen, false));
        rested(window, at_ms + 500.0);
    };
    press(&mut window, "status-toggle", 200.0);
    press(&mut window, "status-listening", 1_000.0);
    assert!(engine.show_mode().listening.is_some());
    let said = |window: &mut Headless| window.in_runtime(|| crate::status::describe(&screen))["notices"]["other"].to_string();
    assert!(said(&mut window).contains("Listening"), "{}", said(&mut window));
    // A render says in the list that it waits, and after it that it goes on.
    let render = engine.jobs.start("Rendering".into(), 0, true);
    let listed = |window: &mut Headless, at_ms: f64| {
        window.in_runtime(|| screen.status.sample(&screen, false));
        rested(window, at_ms);
        window.tree().snapshot()
    };
    assert!(listed(&mut window, 1_700.0).contains("Waits while you listen"));
    press(&mut window, "status-listening", 2_000.0);
    assert!(engine.show_mode().listening.is_none());
    assert!(!said(&mut window).contains("Listening"));
    let after = listed(&mut window, 2_700.0);
    assert!(after.contains("Rendering") && !after.contains("Waits while"));
    engine.jobs.finish(render);
}
