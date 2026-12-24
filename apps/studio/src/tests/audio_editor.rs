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
    window.does(|screen| {
        screen.audio_remote.feed(&tool_host::host::Raw::Down {
            at,
            held: tool::Held::default(),
            button: tool::Button::Left,
            clicks: 1,
        })
    });
    window.settle();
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
