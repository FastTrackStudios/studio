//! The window as big as a laptop's (1280 × 800) and as a desk's: what leaves
//! the song more of it when it's small, and what a person said about it
//! since. The pictures are in `target/tmp/laptop`.

use super::common::Room;
use super::strip_lists::shown_over;
use super::toolbars::drawn::click;

use dioxus::prelude::ReadableExt;
use headless_window::Headless;
use project::ProjectState;
use timeline_view::PointerInput;
use timeline_view_model::pointing::Target;
use track::{Track, TrackId};

use crate::screen::Screen;

const LAPTOP: (u32, u32) = (1280, 800);
const DESK: (u32, u32) = (1920, 1080);

fn opened(size: (u32, u32)) -> (Room, Headless, Screen) {
    let song = ProjectState::from_parts([Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass guitar")], []);
    let (room, _cody, window, screen) = shown_over(song, size, "Edit");
    (room, window, screen)
}

/// Where `target` is in the window.
fn at(window: &mut Headless, screen: &Screen, target: &str) -> f64 {
    let input = PointerInput::Place {
        at: Target::parse(target).expect("a target"),
    };
    let there = window.in_runtime(|| crate::control::point_in(screen, input)).expect("it's drawn");
    there["at"][0].as_f64().expect("a point")
}

fn picture(window: &mut Headless, name: &str) {
    let out = std::path::Path::new(crate::tests::target_tmpdir()).join("laptop");
    std::fs::create_dir_all(&out).expect("a folder for the pictures");
    headless_window::write_png(&out.join(name), &window.pixels()).expect("pictured");
}

fn rested(window: &mut Headless, at_ms: f64) {
    window.settle(at_ms);
    let _ = window.pixels();
    window.settle(at_ms + 16.0);
}

#[test]
fn a_laptops_track_rows_are_narrower_and_their_switches_are_pressed_where_theyre_drawn() {
    let (_desk, mut wide, wide_screen) = opened(DESK);
    let full = f64::from(timeline_view::tcp::panel_width(&theme::Look::fts()));
    let solo = at(&mut wide, &wide_screen, "tcp:1@solo");
    let (_room, mut window, screen) = opened(LAPTOP);
    picture(&mut window, "rows.png");
    let narrow = f64::from(timeline_view::tcp::NARROW);
    let now = at(&mut window, &screen, "tcp:1@solo");
    assert!(
        (solo - now - (full - narrow)).abs() < 1.0,
        "at the panel's right: {now}, {solo} on a desk"
    );
    let lanes = window.find("[data-lanes=origin]").expect("the lanes");
    assert!(now < f64::from(lanes.0), "in the panel: {now}, {lanes:?}");
    let input = PointerInput::Place {
        at: Target::parse("tcp:1@mute").expect("a target"),
    };
    let there = window.in_runtime(|| crate::control::point_in(&screen, input)).expect("it's drawn");
    let [x, y] = [0, 1].map(|n| there["at"][n].as_f64().expect("a point") as f32);
    window.down((x, y), 200.0);
    window.up((x, y), 230.0);
    rested(&mut window, 260.0);
    let muted = window.in_runtime(|| screen.project.peek().mixer.strip(TrackId(1)).muted);
    assert!(muted, "the press on M mutes its track");
}

#[test]
fn a_laptops_loudness_is_folded_until_its_edge_is_pressed_and_a_desks_can_be() {
    for (size, folded) in [(LAPTOP, true), (DESK, false)] {
        let (_room, mut window, _screen) = opened(size);
        let shown = |window: &Headless| window.find("[data-loudness=folded]").is_none();
        assert_eq!(shown(&window), !folded, "{size:?}");
        let lufs = |window: &Headless| window.find("[data-master-history=open]").is_some();
        assert_eq!(lufs(&window), !folded, "{size:?}: its buttons go with it");
        picture(&mut window, &format!("loudness-{}.png", size.0));
        click(&mut window, "[data-loudness-fold]", 200.0);
        rested(&mut window, 300.0);
        assert_eq!((shown(&window), lufs(&window)), (folded, folded), "{size:?}, pressed");
        picture(&mut window, &format!("loudness-{}-pressed.png", size.0));
        click(&mut window, "[data-loudness-fold]", 400.0);
        rested(&mut window, 500.0);
        assert_eq!(shown(&window), !folded, "{size:?}, pressed again");
    }
}

/// The browser and the inspector together were two fifths of a laptop's
/// window. A desk's keeps both, and has both again after it was small.
#[test]
fn a_laptop_shows_one_of_the_browser_and_the_inspector_and_a_desk_both() {
    use dock_model::dockspace::{AreaRef, Shown, Side};
    let showing = |window: &mut Headless, screen: &Screen| {
        window.in_runtime(|| {
            let space = screen.dock().expect("its panels").space();
            let open = space.edges.get(Side::Left).shown == Shown::Open;
            ["browser", "inspector"].map(|kind| {
                open && space
                    .of_kind(kind)
                    .any(|panel| matches!(space.locate(panel.id), Some((AreaRef::Edge(Side::Left), _))))
            })
        })
    };
    let press = |window: &mut Headless, screen: &Screen, kind: &str, at_ms: f64| {
        window.in_runtime(|| screen.toggle_panel(kind)).expect("a panel");
        rested(window, at_ms);
    };
    let (_room, mut window, screen) = opened(LAPTOP);
    press(&mut window, &screen, "browser", 100.0);
    assert_eq!(showing(&mut window, &screen), [true, false]);
    press(&mut window, &screen, "inspector", 200.0);
    assert_eq!(showing(&mut window, &screen), [false, true], "in its place");
    picture(&mut window, "inspector.png");
    press(&mut window, &screen, "browser", 300.0);
    assert_eq!(showing(&mut window, &screen), [true, false]);
    press(&mut window, &screen, "browser", 400.0);
    assert_eq!(showing(&mut window, &screen), [false, false], "a second press shuts it");

    let (_desk, mut window, screen) = opened(DESK);
    press(&mut window, &screen, "inspector", 100.0);
    press(&mut window, &screen, "browser", 200.0);
    assert_eq!(showing(&mut window, &screen), [true, true]);
    window.in_runtime(|| screen.window_is(true));
    assert_eq!(showing(&mut window, &screen), [true, false], "small: the one opened last");
    press(&mut window, &screen, "inspector", 300.0);
    assert_eq!(showing(&mut window, &screen), [false, true]);
    window.in_runtime(|| screen.window_is(false));
    assert_eq!(showing(&mut window, &screen), [true, true], "both, as they were");
}
