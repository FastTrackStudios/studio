//! The default profile's keys, in the window, each through the same one
//! `execute` every panel uses: a key goes to `Screen::key` (what the
//! window's key handler calls), the profile says what its binding names (a
//! Studio command, its REAPER id read as one), and that runs as the named
//! actions it asks for now.

mod common;

use common::{Room, Window, engine};
use dioxus::prelude::*;
use item::{Item, ItemId};
use key_bindings::Context;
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

/// A key going down, as the window reports it, with Ctrl, Alt and Shift as given.
fn down(window: &mut Window, key: &str, ctrl: bool, alt: bool, shift: bool) -> bool {
    let chord = studio::keys::chord(key, ctrl, alt, shift, false).expect("a key");
    window.does(|screen| screen.key(chord, false, false))
}

/// A key going up.
fn up(window: &mut Window, key: &str) {
    let key = studio::keys::released(key).expect("a key");
    window.does(|screen| screen.key_up(&key));
}

/// A key tapped: down, then up.
fn press(window: &mut Window, key: &str, ctrl: bool, alt: bool, shift: bool) -> bool {
    let taken = down(window, key, ctrl, alt, shift);
    up(window, key);
    taken
}

fn refused(window: &mut Window) -> Option<String> {
    window.does(|screen| screen.refused.peek().clone())
}

fn line(window: &mut Window) -> Option<String> {
    window.does(|screen| screen.key_line.peek().clone())
}

fn which_key(window: &mut Window) -> Option<which_key::WhichKey> {
    window.does(|screen| screen.which_key.peek().clone())
}

fn project(window: &Window) -> ProjectState {
    window.screen.studio().borrow().project()
}

fn selected_tracks(window: &Window) -> Vec<TrackId> {
    window.screen.studio().borrow().timeline().presence.tracks.clone()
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
fn j_and_k_step_the_track_selection() {
    let (_room, mut window) = opened();
    assert!(press(&mut window, "j", false, false, false), "j is the profile's");
    assert_eq!(selected_tracks(&window), [TrackId(1)], "none selected: the first");
    press(&mut window, "j", false, false, false);
    assert_eq!(selected_tracks(&window), [TrackId(2)], "j: the next");
    press(&mut window, "j", false, false, false);
    assert_eq!(selected_tracks(&window), [TrackId(2)], "the last stays");
    press(&mut window, "k", false, false, false);
    assert_eq!(selected_tracks(&window), [TrackId(1)], "k: the one before");
    press(&mut window, "J", false, false, true);
    assert_eq!(selected_tracks(&window), [TrackId(1), TrackId(2)], "Shift+J adds the next");
    assert_eq!(refused(&mut window), None);
}

#[test]
fn a_prefix_shows_which_key_until_its_next_key_and_a_stray_key_does_nothing() {
    let (_room, mut window) = opened();
    assert!(press(&mut window, "z", false, false, false), "z opens the zoom group");
    let shown = which_key(&mut window).expect("which-key shows what follows z");
    assert_eq!((shown.typed.as_str(), shown.title.as_str()), ("z", "Zoom"));
    assert!(shown.entries.iter().any(|entry| entry.key == "x"), "z x among them: {shown:?}");
    assert!(!press(&mut window, "§", false, false, false), "a key no binding has is the window's, not the profile's");
    assert_eq!(which_key(&mut window), None, "and the sequence is gone");
    assert_eq!(refused(&mut window), None);
}

#[test]
fn escape_cancels_a_sequence() {
    let (_room, mut window) = opened();
    press(&mut window, "z", false, false, false);
    assert!(press(&mut window, "Escape", false, false, false), "Escape is taken");
    assert_eq!(which_key(&mut window), None);
    assert_eq!(refused(&mut window), None);
}

#[test]
fn a_held_first_key_keeps_its_group_open() {
    let (_room, mut window) = opened();
    down(&mut window, "z", false, false, false);
    press(&mut window, "x", false, false, false);
    assert!(which_key(&mut window).is_some(), "z still down: its group stays open after z x");
    up(&mut window, "z");
    assert_eq!(which_key(&mut window), None, "z up: gone");
}

#[test]
fn a_key_a_panel_used_is_not_the_profiles_and_a_panel_names_its_context() {
    let (_room, mut window) = opened();
    let chord = studio::keys::chord("j", false, false, false, false).expect("a key");
    assert!(!window.does(|screen| screen.key(chord.clone(), false, true)), "the arrangement's tool took it");
    assert!(selected_tracks(&window).is_empty(), "so no track was stepped to");
    // In the MIDI editor, j is its own binding (a MIDI section id not served yet).
    window.does(|screen| screen.key_in(Context::Midi));
    assert!(window.does(|screen| screen.key(chord.clone(), false, false)), "the MIDI editor's j");
    assert!(refused(&mut window).is_some_and(|why| why.contains("isn't served here yet")), "{:?}", refused(&mut window));
    assert!(selected_tracks(&window).is_empty(), "not the arrangement's");
}
