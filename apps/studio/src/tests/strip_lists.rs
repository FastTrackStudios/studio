//! The lists a mixer strip opens, in a window drawn by Blitz: its section
//! pressed, a row picked with the pointer, and the document and the engine
//! changed. The pictures are in `target/tmp/strip-lists`.

use super::common::{Room, engine};
use super::toolbars::drawn::{click, drawn};

use std::{cell::RefCell, rc::Rc};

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

/// Cody's window with the mixer shown, over a Drums folder with a kick and
/// a snare, and a reverb bus.
fn mixing() -> (Room, Rc<RefCell<Studio>>, Headless, Screen) {
    let engine = engine();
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
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let (mut window, screen) = drawn((1600, 1100), cody.clone(), "Mix");
    // A song opens with its folders shut.
    window.in_runtime(|| {
        screen.run_action(
            timeline::TimelineAction::FoldTrack {
                track: DRUMS,
                folded: false,
            }
            .into(),
        )
    });
    settle(&mut window, 50.0);
    (room, cody, window, screen)
}

fn settle(window: &mut Headless, at_ms: f64) {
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
    window.move_to(at, false, at_ms);
    settle(window, at_ms);
    assert!(
        window.find(&format!("[data-menu-flyout={}]", value(label))).is_some(),
        "{label} opened"
    );
}

fn picture(window: &mut Headless, name: &str) {
    let out = std::path::Path::new(crate::tests::target_tmpdir()).join("strip-lists");
    std::fs::create_dir_all(&out).expect("a folder for the pictures");
    headless_window::write_png(&out.join(name), &window.pixels()).expect("pictured");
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
