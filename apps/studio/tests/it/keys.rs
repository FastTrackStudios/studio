//! The default profile's transport and edit keys, in the window, each
//! through the same one `execute` every panel uses: a key goes to
//! `Screen::key` (what the window's key handler calls), the profile says
//! what its binding names, and that runs as a named action.

use crate::common;

use common::{Room, Window, engine};
use dioxus::prelude::*;
use item::{Item, ItemId};
use project::{Project, ProjectState};
use timeline::{Pick, TimelineAction};
use track::{Track, TrackAction, TrackId};

fn opened() -> (Room, Window) {
    let engine = engine();
    let song = ProjectState::from_parts(
        [Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")],
        [Item::new(ItemId(10), TrackId(1), "audio", 1.0, 2.0), Item::new(ItemId(11), TrackId(2), "audio", 2.0, 2.0)],
    );
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let window = Window::open(cody, Some(room.hub.clone()));
    (room, window)
}

/// Press a key, as the window reports it, with Ctrl, Alt and Shift as given.
fn press(window: &mut Window, key: &str, ctrl: bool, alt: bool, shift: bool) -> bool {
    let chord = studio::keys::chord(key, ctrl, alt, shift, false).expect("a key");
    window.does(|screen| screen.key(chord))
}

fn refused(window: &mut Window) -> Option<String> {
    window.does(|screen| screen.refused.peek().clone())
}

fn line(window: &mut Window) -> Option<String> {
    window.does(|screen| screen.key_line.peek().clone())
}

fn project(window: &Window) -> ProjectState {
    window.screen.studio().borrow().project()
}

#[test]
fn space_plays_and_stops() {
    let (_room, mut window) = opened();
    assert!(press(&mut window, " ", false, false, false), "space is the profile's");
    assert_eq!(refused(&mut window), None, "the engine took Play");
    assert_eq!(line(&mut window).as_deref(), Some("<space> → Play / Stop"));
}

#[test]
fn ctrl_z_undoes_and_ctrl_shift_z_redoes_this_persons_step() {
    let (_room, mut window) = opened();
    window.does(|screen| screen.run_action(TrackAction::RenameTrack { id: TrackId(2), name: "Bass DI".into() }.into()));
    assert_eq!(project(&window).tracks.get(TrackId(2)).expect("bass").name, "Bass DI");

    press(&mut window, "z", true, false, false);
    assert_eq!(project(&window).tracks.get(TrackId(2)).expect("bass").name, "Bass", "Ctrl+Z undid the rename");
    press(&mut window, "Z", true, false, true);
    assert_eq!(project(&window).tracks.get(TrackId(2)).expect("bass").name, "Bass DI", "Ctrl+Shift+Z redid it");
    assert_eq!(refused(&mut window), None);
}

#[test]
fn delete_removes_the_selected_items_as_one_step() {
    let (_room, mut window) = opened();
    window.does(|screen| screen.run_action(TimelineAction::SelectItems { items: vec![ItemId(10), ItemId(11)], how: Pick::Only }.into()));
    press(&mut window, "Delete", false, false, false);
    assert!(project(&window).items.all().is_empty(), "both selected items are gone");
    assert!(window.screen.studio().borrow().timeline().presence.items.is_empty(), "and not selected any more");

    press(&mut window, "z", true, false, false);
    assert_eq!(project(&window).items.all().len(), 2, "one undo brings both back: one step");
}

#[test]
fn plus_and_minus_zoom_this_window() {
    let (_room, mut window) = opened();
    let zoom = |window: &Window| window.screen.studio().borrow().timeline().view.zoom;
    let before = zoom(&window);
    press(&mut window, "+", false, false, true);
    assert_eq!(zoom(&window), before * 1.25, "+ zooms in");
    press(&mut window, "-", false, false, false);
    assert_eq!(zoom(&window), before, "- zooms back out");
}

#[test]
fn a_prefix_waits_for_its_next_key_and_a_stray_key_does_nothing() {
    let (_room, mut window) = opened();
    assert!(press(&mut window, "z", false, false, false), "z opens the zoom tree");
    assert_eq!(line(&mut window).as_deref(), Some("z …"));
    assert!(!press(&mut window, "§", false, false, false), "a key no binding has is the window's, not the profile's");
    assert_eq!(refused(&mut window), None);
}
