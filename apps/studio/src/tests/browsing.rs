//! The browser at the window's left, used with the pointer: an effect is
//! picked by a press, and added to the selected track by its +, a double
//! click or Enter, its window open.

use dioxus::prelude::ReadableExt as _;
use headless_window::Headless;
use project::ProjectState;
use track::{Track, TrackId};

use super::common::Room;
use super::strip_lists::{double_click, picture, place, settle, shown_over};
use super::toolbars::drawn::click;
use crate::screen::Screen;

const KICK: TrackId = TrackId(2);

/// The window with the browser at its plug-ins, the kick selected or not.
fn at_the_plugins(selected: bool) -> (Room, Headless, Screen) {
    let song = ProjectState::from_parts([Track::new(KICK, "Kick")], []);
    let (room, _cody, mut window, screen) = shown_over(song, (1920, 1080), "Edit");
    window.in_runtime(|| {
        if selected {
            let (tracks, how) = (vec![KICK], timeline::Pick::Only);
            screen.run_action(timeline::TimelineAction::SelectTracks { tracks, how }.into());
        }
        screen.toggle_panel("browser").expect("a panel");
    });
    settle(&mut window, 100.0);
    click(&mut window, "[data-browser-source=plugins]", 200.0);
    settle(&mut window, 300.0);
    (room, window, screen)
}

fn effects_on_the_kick(window: &mut Headless, screen: &Screen) -> usize {
    window.in_runtime(|| {
        let project = screen.project.peek();
        let chain = project.effects.chain(effect_chains::Owner::Track(KICK));
        chain.map_or(0, |chain| chain.lanes.iter().map(|lane| lane.blocks.len()).sum())
    })
}

#[test]
fn a_press_picks_an_effect_a_search_found_and_enter_adds_it() {
    let (_room, mut window, screen) = at_the_plugins(true);
    click(&mut window, "[data-browser-search]", 400.0);
    for (n, key) in ["c", "o", "m", "p"].into_iter().enumerate() {
        window.key(key, 500.0 + 60.0 * n as f64);
    }
    settle(&mut window, 800.0);
    click(&mut window, "[data-browser-item=Compressor]", 900.0);
    assert!(
        window.find("[data-browser-item=Compressor][data-picked=true]").is_some(),
        "picked, and the search as it was"
    );
    assert!(window.find("[data-browser-chip=FastTrackStudio]").is_some(), "its chips too");
    assert_eq!(effects_on_the_kick(&mut window, &screen), 0, "only picked");
    window.key("Enter", 1_100.0);
    settle(&mut window, 1_200.0);
    assert_eq!(effects_on_the_kick(&mut window, &screen), 1);
}

#[test]
fn a_double_click_adds_an_effect_and_its_window_opens() {
    let (_room, mut window, screen) = at_the_plugins(true);
    // The folder's own double click opens it, and adds nothing of what's in it.
    let folder = window.middle("[data-browser-item=Effects]").expect("the effects");
    // Pressed twice here: on a slow computer `double_click` presses again, by
    // then on what the folder holds.
    for _ in 0..2 {
        window.down(folder, 400.0);
        window.up(folder, 400.0);
    }
    settle(&mut window, 420.0);
    assert!(window.find("[data-browser-item=EQ]").is_some(), "opened");
    assert_eq!(effects_on_the_kick(&mut window, &screen), 0);
    let effect = window.middle("[data-browser-item=De-esser]").expect("one of ours, on screen");
    double_click(&mut window, effect, 700.0);
    assert_eq!(effects_on_the_kick(&mut window, &screen), 1);
    assert!(window.find("[data-effect-window]").is_some(), "its window with it");
}

#[test]
fn the_plus_adds_to_the_selected_track_and_says_so_with_none() {
    let (_room, mut window, screen) = at_the_plugins(true);
    click(&mut window, "[data-browser-item=Effects]", 400.0);
    click(&mut window, "[data-browser-add=EQ]", 500.0);
    settle(&mut window, 600.0);
    assert_eq!(effects_on_the_kick(&mut window, &screen), 1);
    assert!(window.find("[data-effect-window]").is_some(), "as a strip's + opens it");

    let (_room, mut window, screen) = at_the_plugins(false);
    click(&mut window, "[data-browser-item=Effects]", 400.0);
    click(&mut window, "[data-browser-add=EQ]", 500.0);
    assert_eq!(effects_on_the_kick(&mut window, &screen), 0);
    let said = window.in_runtime(|| screen.refused.peek().clone());
    assert_eq!(said.as_deref(), Some("Select a track to add it to"));
}

/// The link follows what's picked in the inspector: with no inspector there
/// is nothing to follow.
#[test]
fn the_browsers_link_is_there_only_with_the_inspector() {
    let (_room, mut window, screen) = at_the_plugins(false);
    assert!(window.find("[data-browser-link]").is_none());
    window.in_runtime(|| screen.toggle_panel("inspector")).expect("a panel");
    settle(&mut window, 400.0);
    assert!(window.find("[data-browser-link]").is_some());
}

/// `row` dragged out of the browser and let go at `to`.
fn drag(window: &mut Headless, row: &str, to: (f32, f32), at: f64) {
    let from = window.middle(row).unwrap_or_else(|| panic!("{row} is on screen"));
    window.down(from, at);
    window.move_to(((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0), true, at + 40.0);
    window.move_to(to, true, at + 80.0);
    window.up(to, at + 120.0);
    settle(window, at + 300.0);
}

fn kinds_on(window: &mut Headless, screen: &Screen, track: TrackId) -> Vec<String> {
    window.in_runtime(|| {
        let project = screen.project.peek();
        let chain = project.effects.chain(effect_chains::Owner::Track(track));
        let blocks = chain.into_iter().flat_map(|chain| chain.lanes.iter().flat_map(|lane| &lane.blocks));
        blocks.map(|block| block.kind.processor().to_string()).collect()
    })
}

#[test]
fn a_row_dragged_out_goes_where_its_let_go_and_undoes_in_one() {
    let (_room, mut window, screen) = at_the_plugins(false);
    click(&mut window, "[data-browser-item=Effects]", 400.0);
    let lane = place(&mut window, &screen, "tcp:2@name");
    let lanes = (900.0, lane.1);
    drag(&mut window, "[data-browser-item=EQ]", lanes, 600.0);
    assert_eq!(kinds_on(&mut window, &screen, KICK), ["fts:eq"], "on its lane: on the track");

    let slot = window.middle("[data-fx-slot-named=EQ]").expect("in the mixer");
    drag(&mut window, "[data-browser-item=Gate]", (slot.0, slot.1 - 6.0), 1_200.0);
    assert_eq!(kinds_on(&mut window, &screen, KICK), ["fts:gate", "fts:eq"], "in the gap over it");
    picture(&mut window, "browser-dropped.png");
    // Let go in the browser it came from, it's only a press.
    let over = window.middle("[data-browser-item=Compressor]").unwrap();
    drag(&mut window, "[data-browser-item=Limiter]", over, 1_800.0);
    assert_eq!(kinds_on(&mut window, &screen, KICK).len(), 2);
    let undone = window.in_runtime(|| {
        screen.run_command(key_bindings::Command::Undo);
        screen.run_command(key_bindings::Command::Undo);
        screen
            .project
            .peek()
            .effects
            .chains()
            .iter()
            .all(|owned| owned.chain.lanes.iter().all(|lane| lane.blocks.is_empty()))
    });
    assert!(undone, "a step each");
}

#[test]
fn an_instrument_and_a_template_let_go_under_the_tracks_are_new_ones() {
    let (_room, mut window, screen) = at_the_plugins(false);
    click(&mut window, "[data-browser-item=Instruments]", 400.0);
    let row = place(&mut window, &screen, "tcp:2@name");
    let under = (900.0, row.1 + 200.0);
    drag(&mut window, "[data-browser-item=Drum\u{a0}kit]", under, 600.0);
    let made = window.in_runtime(|| {
        let project = screen.project.peek();
        let track = project.tracks.all().last().unwrap().clone();
        (track.id, track.name.clone(), project.mixer.strip(track.id).armed)
    });
    assert_eq!((made.1.as_str(), made.2), ("Drum kit", true));
    assert_eq!(kinds_on(&mut window, &screen, made.0), ["fts:layers"]);
    click(&mut window, "[data-browser-source=templates]", 1_200.0);
    settle(&mut window, 1_300.0);
    // Clear of the kit's window, which came up with it.
    drag(&mut window, "[data-browser-item=Bass]", (1_800.0, under.1), 1_400.0);
    let bass = window.in_runtime(|| screen.project.peek().tracks.all().iter().any(|track| track.name == "Bass"));
    assert!(bass);
}
