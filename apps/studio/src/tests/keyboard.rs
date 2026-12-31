//! The keyboard in the window: Cmd+K opens it, the computer's keys play it
//! while it's open and are the window's again once it's closed, and one
//! press makes the selected track hear it.

use super::common;

use common::{Room, Window, engine};
use dioxus::prelude::ReadableExt as _;
use project::{Project, ProjectState};
use std::time::{Duration, Instant};
use track::{Track, TrackId};

const KEYS: TrackId = TrackId(1);

fn window() -> (Room, Window) {
    let engine = engine();
    let song = ProjectState::from_parts([Track::new(KEYS, "Organ")], []);
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let studio = room.join(1, "Someone");
    room.pump();
    let mut window = Window::open_on(studio, Some(room.hub.clone()), "Session");
    window.does(|screen| {
        screen.run_action(actions::Action::from(timeline::TimelineAction::SelectTracks {
            tracks: vec![KEYS],
            how: timeline::Pick::Only,
        }));
    });
    window.settle();
    (room, window)
}

fn key(window: &mut Window, keys: &str) -> bool {
    let chord = key_bindings::Keys::parse(keys).expect("keys").0.remove(0);
    let took = window.does(|screen| screen.key(chord, false, false));
    window.settle();
    took
}

fn up(window: &mut Window, key: &str) {
    window.does(|screen| screen.key_up(key, false));
    window.settle();
}

fn is_down(window: &Window, note: u8) -> bool {
    window.html().contains(&format!("data-key=\"{note}\" data-down=\"true\""))
}

#[test]
fn cmd_k_opens_it_and_the_keys_play_until_its_closed() {
    let (_room, mut window) = window();
    assert!(key(&mut window, "<C-k>"));
    assert!(window.html().contains("data-keyboard=\"\""), "open");
    assert!(key(&mut window, "a"));
    assert!(is_down(&window, 48), "{}", window.html());
    up(&mut window, "a");
    assert!(!is_down(&window, 48));

    // No ports are open here: the engine says so, which it can only of a
    // note that reached it.
    let started = Instant::now();
    while window.does(|screen| screen.refused.peek().is_none()) {
        assert!(started.elapsed() < Duration::from_secs(20), "the engine never answered");
        key(&mut window, "s");
        up(&mut window, "s");
        std::thread::yield_now();
    }
    let said = window.does(|screen| screen.refused.peek().clone()).unwrap_or_default();
    assert!(said.contains("MIDI ports"), "{said}");

    // Held as it's closed: let go of, and the keys are the window's again.
    key(&mut window, "a");
    assert!(key(&mut window, "<C-k>"));
    assert!(!window.html().contains("data-keyboard=\"\""), "closed");
    assert!(key(&mut window, "<C-k>"));
    assert!(!is_down(&window, 48), "nothing held over");
    key(&mut window, "<C-k>");
    window.does(|screen| assert!(!screen.play_key(&key_bindings::Keys::parse("a").expect("a key").0[0], false)));
}

#[test]
fn one_press_makes_the_selected_track_hear_it() {
    let (mut room, mut window) = window();
    key(&mut window, "<C-k>");
    assert!(window.html().contains("data-keyboard-listen=\"Organ\""));
    window.does(|screen| crate::keyboard::listen(screen, KEYS));
    room.pump();
    window.tick();
    window.settle();
    let strip = window.does(|screen| screen.project.peek().mixer.strip(KEYS));
    assert!(strip.armed && strip.hears_input(true, false), "{strip:?}");
    let keyboard = mixer::Input::Midi {
        device: Some(mixer::VIRTUAL_KEYBOARD),
        channel: None,
    };
    assert_eq!(strip.input, Some(keyboard));
    assert!(window.html().contains("data-keyboard-on=\"Organ\""), "and it's said");
    window.does(|screen| screen.run_named("command.undo"));
    room.pump();
    window.tick();
    let strip = window.does(|screen| screen.project.peek().mixer.strip(KEYS));
    assert_eq!((strip.armed, strip.input == Some(keyboard)), (false, false), "one step to undo");
}
