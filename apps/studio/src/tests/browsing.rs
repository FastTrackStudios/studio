//! The browser at the window's left, used with the pointer: an effect is
//! picked by a press, and added to the selected track by its +, a double
//! click or Enter, its window open.

use dioxus::prelude::ReadableExt as _;
use headless_window::Headless;
use project::ProjectState;
use track::{Track, TrackId};

use super::common::Room;
use super::strip_lists::{double_click, settle, shown_over};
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
