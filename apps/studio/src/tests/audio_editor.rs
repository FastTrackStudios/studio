//! The audio editor in the window: a double-click opens it on the kit, its
//! keys are the keymap's, and what it asks for is done.

use super::common;

use audio_editor::{AudioEditorAction, Side};
use audio_item::AudioItem;
use common::{Room, Window, engine};
use dioxus::prelude::ReadableExt as _;
use item::{Item, ItemId};
use project::{Project, ProjectState};
use timeline_view_model::tools::Opens;
use track::{Track, TrackId};

fn room() -> Room {
    let engine = engine();
    let audio = |id: u64, track: u64| Item {
        data: AudioItem::new("Media/kick.wav").to_data(),
        ..Item::new(ItemId(id), TrackId(track), audio_item::KIND, 0.0, 8.0)
    };
    let inside = |id: u64, name: &str| Track {
        parent: Some(TrackId(1)),
        ..Track::new(TrackId(id), name)
    };
    let song = ProjectState::from_parts(
        [
            Track::new(TrackId(1), "Drums"),
            inside(2, "Kick In"),
            inside(3, "Snare Top"),
            Track::new(TrackId(4), "Bass"),
        ],
        [audio(20, 2), audio(30, 3), audio(40, 4)],
    );
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    Room::new(engine, 0)
}

fn key(window: &mut Window, keys: &str) -> bool {
    let chord = key_bindings::Keys::parse(keys).expect("keys").0.remove(0);
    window.does(|screen| {
        screen.key_in(key_bindings::Context::Custom(audio_editor_view::CONTEXT.to_owned()));
        screen.key(chord, false, false)
    })
}

/// The editor's lanes given a size: nothing is painted here.
fn sized(window: &mut Window) {
    window.settle();
    assert!(
        window.does(|screen| screen.audio_remote.sized((1000.0, 600.0))),
        "the editor's shown"
    );
    window.settle();
}

/// The left button pressed at `from` and let go at `to`.
fn drag(window: &mut Window, from: tool::Point, to: tool::Point) {
    use tool_host::host::Raw;
    let held = tool::Held::default();
    let press = Raw::Down {
        at: from,
        held,
        button: tool::Button::Left,
        clicks: 1,
    };
    for raw in [press, Raw::Move { at: to, held }, Raw::Up { at: to, held }] {
        window.does(|screen| screen.audio_remote.feed(&raw));
    }
    window.settle();
}

/// The lanes drawn now, by name.
fn lanes(window: &mut Window) -> Vec<String> {
    let drawn = window.does(|screen| screen.audio_remote.geometry()).expect("the editor's drawn");
    drawn.of_kind("audio-lane").map(|lane| lane.text("name").to_owned()).collect()
}

fn wide(window: &mut Window) -> f64 {
    let drawn = window.does(|screen| screen.audio_remote.geometry()).expect("the editor's drawn");
    drawn.of_kind("audio-item").next().map_or(0.0, |item| item.rect.w)
}

#[test]
fn a_double_click_opens_the_kit_and_never_hides_the_editor() {
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open_on(cody, None, "MIDI");
    assert!(window.html().contains(r#"data-midi-editor="none""#), "nothing open");

    window.does(|screen| screen.open_editor(Opens::Folder(TrackId(1))));
    sized(&mut window);
    assert!(window.html().contains(r#"data-audio-editor="Drums""#), "the folder's mics");
    assert_eq!(lanes(&mut window), ["Kick In", "Snare Top"]);

    window.does(|screen| screen.open_editor(Opens::Item(ItemId(40))));
    window.settle();
    assert!(window.html().contains(r#"data-audio-editor="Bass""#), "still there, on the bass");
    assert_eq!(lanes(&mut window), ["Bass"]);
}

#[test]
fn its_keys_are_the_keymaps_and_a_click_in_it_picks_and_seeks() {
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open_on(cody.clone(), None, "MIDI");
    window.does(|screen| screen.open_editor(Opens::Item(ItemId(20))));
    sized(&mut window);
    let before = wide(&mut window);
    assert!(before > 0.0, "drawn");
    assert!(key(&mut window, "="), "the keymap's");
    window.settle();
    assert!((wide(&mut window) / before - 1.5).abs() < 1e-6, "nearer");

    let at = {
        let drawn = window.does(|screen| screen.audio_remote.geometry()).expect("drawn");
        let lane = drawn.of_kind("audio-lane").nth(1).expect("the snare").rect;
        tool::Point {
            x: lane.w / 2.0,
            y: lane.y + lane.h / 2.0,
        }
    };
    drag(&mut window, at, at);
    let picked: Vec<u64> = cody.borrow().timeline().presence.items.iter().map(|item| item.0).collect();
    assert_eq!(picked, [20, 30], "both mics' items at that moment");
}

#[test]
fn what_it_shows_is_the_windows_own() {
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open_on(cody, None, "MIDI");
    window.does(|screen| screen.run_audio_edit(audio_editor_view::Edit::View(AudioEditorAction::ShowSide { side: Side::Recorded })));
    assert_eq!(window.does(|screen| screen.audio_shown.peek().side), Side::Recorded);
}

#[test]
fn a_kits_hits_are_dragged_nudged_locked_deleted_and_undone() {
    use editing::{ClassLabel, EditGroup, EditGroupId, EditingAction, Event, EventId, GroupTrack, Origin};
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    let kick = ClassLabel::new("Kick");
    let mut group = EditGroup::new(EditGroupId(1), "Drums", edit_classes_dsp::presets::drums());
    group.tracks = [(2, "Kick"), (3, "Snare")].map(|(track, class)| GroupTrack::new(TrackId(track), [ClassLabel::new(class)])).to_vec();
    group.events = [("k1", 1.0), ("k2", 3.0)].map(|(id, at)| Event::new(EventId(id.into()), kick.clone(), at)).to_vec();
    super::common::run(&cody, EditingAction::AddEditGroup { group }).expect("the kit");
    room.pump();
    let mut window = Window::open_on(cody.clone(), None, "MIDI");
    window.does(|screen| screen.open_editor(Opens::Folder(TrackId(1))));
    sized(&mut window);
    let page = window.html();
    assert!(page.contains(r#"data-hit-row="Kick""#) && page.contains(r#"data-hits="2""#), "the kick's row counts its hits");
    let hits = || -> Vec<(f64, Origin)> {
        let project = cody.borrow().project();
        project.editing.group(EditGroupId(1)).expect("the kit").events.iter().map(|event| (event.at, event.origin)).collect()
    };
    let near = |at: f64, want: f64| (at - want).abs() < 2e-3;

    // The first hit, dragged half a second later.
    let (from, to) = {
        let drawn = window.does(|screen| screen.audio_remote.geometry()).expect("drawn");
        let lane = drawn.of_kind("audio-lane").next().expect("the kick").rect;
        let item = drawn.of_kind("audio-item").next().expect("its item").rect;
        let at = |seconds: f64| tool::Point { x: item.x + item.w * seconds / 8.0, y: lane.y + lane.h / 2.0 };
        (at(1.0), at(1.5))
    };
    drag(&mut window, from, to);
    assert!(near(hits()[0].0, 1.5), "dragged: {:?}", hits());

    // It's still picked: nudged, locked, taken away, each a step of its own.
    assert!(key(&mut window, "<S-right>"));
    window.settle();
    assert!(near(hits()[0].0, 1.51), "nudged: {:?}", hits());
    assert!(key(&mut window, "<tab>"));
    window.settle();
    let drawn = window.does(|screen| screen.audio_remote.geometry()).expect("drawn");
    let picked: Vec<bool> = drawn.of_kind("audio-hit").map(|hit| hit.flag("selected")).collect();
    assert_eq!(picked, [false, true], "on to the next");
    assert!(key(&mut window, "l"));
    window.settle();
    assert_eq!(hits()[1].1, Origin::Approved);
    assert!(key(&mut window, "<delete>"));
    window.settle();
    assert_eq!(hits().len(), 1);
    super::common::run(&cody, project::HistoryAction::Undo).expect("a step to undo");
    assert_eq!(hits().len(), 2, "one step");
}
