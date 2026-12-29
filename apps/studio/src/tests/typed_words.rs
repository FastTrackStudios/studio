//! What a person types into a panel's field is in the song: when the field is
//! left, and on Enter. In the window drawn by Blitz, which had no `change`
//! event: the words stayed on screen and went nowhere.

use std::{cell::RefCell, rc::Rc, time::Duration};

use dioxus::core::{Runtime, provide_root_context};
use dioxus::prelude::ScopeId;
use headless_window::Headless;
use project::ProjectState;
use track::{Track, TrackId};

use super::common::Room;
use super::strip_lists::{settle, shown_over};
use super::toolbars::drawn::click;
use crate::studio::Studio;

const BASS: TrackId = TrackId(1);

fn write(window: &mut Headless, words: &str, at_ms: f64) {
    for (n, key) in words.chars().enumerate() {
        window.key(&key.to_string(), at_ms + 20.0 * n as f64);
    }
    settle(window, at_ms + 20.0 * words.len() as f64);
}

/// The window of `effect`, alone on a track, drawn by its own panel and not
/// by one of the faces library.
fn plain_panel(effect: &'static str, params: &[(&str, f64)]) -> (Room, Rc<RefCell<Studio>>, Headless) {
    let song = ProjectState::from_parts([Track::new(BASS, "Bass")], []);
    let (room, cody, mut window, screen) = shown_over(song, (1600, 1100), "Mix");
    let mut block = signal::Block::signal("1", effect);
    block.params.extend(params.iter().map(|&(id, value)| (id.to_owned(), value)));
    window.in_runtime(|| {
        Runtime::current().in_scope(ScopeId::ROOT, || {
            provide_root_context(signal_view::OwnControls(match effect {
                "eq" => &["eq"],
                _ => &[],
            }));
        });
        screen.run_action(actions::Action::Effects(effect_chains::EffectsAction {
            owner: effect_chains::Owner::Track(BASS),
            action: signal::ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block,
                at: None,
            },
        }));
    });
    settle(&mut window, 200.0);
    click(&mut window, "[data-fx-slot=1]", 300.0);
    // Its own panel is drawn once the library is read and has none for it.
    window.settle_until_quiet(400.0, Duration::from_millis(100), Duration::from_secs(20));
    settle(&mut window, 500.0);
    (room, cody, window)
}

#[test]
fn a_notes_words_are_in_the_song_when_its_field_is_left() {
    let song = ProjectState::from_parts([Track::new(BASS, "Bass")], []);
    let (_room, cody, mut window, screen) = shown_over(song, (1600, 900), "Session");
    window.in_runtime(|| screen.run_action(workspace::DockAction::TogglePanelKind { kind: "notes".into() }.into()));
    settle(&mut window, 200.0);
    click(&mut window, "[data-notes-add]", 400.0);
    settle(&mut window, 500.0);
    let note = || cody.borrow().project().points_of_interest.points()[0].note.clone();
    assert_eq!(note(), "");
    click(&mut window, "[data-note-text]", 1_000.0);
    write(&mut window, "Too loud", 1_100.0);
    click(&mut window, "[data-notes-panel]", 2_000.0);
    settle(&mut window, 2_100.0);
    assert_eq!(note(), "Too loud");
    // More of it, and Enter.
    click(&mut window, "[data-note-text]", 3_000.0);
    window.key("End", 3_100.0);
    write(&mut window, " here", 3_200.0);
    window.key("Enter", 3_500.0);
    settle(&mut window, 3_600.0);
    assert_eq!(note(), "Too loud here");
}

#[test]
fn an_impulse_responses_file_is_the_one_typed() {
    let (_room, cody, mut window) = plain_panel("bass-channel", &[("a_mic", 6.0)]);
    click(&mut window, "[data-cabinet=true]", 1_000.0);
    settle(&mut window, 1_100.0);
    click(&mut window, "[data-cabinet-file=0]", 1_300.0);
    write(&mut window, "room.wav", 1_400.0);
    click(&mut window, "[data-cabinet=true]", 2_000.0);
    settle(&mut window, 2_100.0);
    let song = cody.borrow().project();
    let state = song.effects.block(1).expect("the channel").2.state.clone();
    assert_eq!(state.as_deref(), Some(r#"["room.wav",null]"#));
}

#[test]
fn a_number_typed_in_the_eqs_plain_panel_is_its_gain() {
    let (_room, cody, mut window) = plain_panel("eq", &[]);
    let gain = || {
        cody.borrow()
            .project()
            .effects
            .block(1)
            .expect("the EQ")
            .2
            .params
            .get("gain_1")
            .copied()
    };
    let field = "[data-number=Gain\u{a0}(dB)]";
    click(&mut window, field, 1_000.0);
    window.key("End", 1_050.0);
    write(&mut window, ".5", 1_100.0);
    window.key("Enter", 1_300.0);
    settle(&mut window, 1_400.0);
    assert_eq!(gain(), Some(0.5), "on Enter");
    click(&mut window, field, 2_000.0);
    window.key("End", 2_050.0);
    write(&mut window, "5", 2_100.0);
    click(&mut window, "[data-number=Frequency\u{a0}(Hz)]", 2_300.0);
    settle(&mut window, 2_400.0);
    assert_eq!(gain(), Some(0.55), "and as it's left");
}
