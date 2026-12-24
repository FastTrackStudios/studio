//! The Project Media Bay, the FX Bay and the Track Manager in a window:
//! each opened by its command (the View menu's, `session do`'s), floating
//! over the window, closed by it again; and a gesture in one runs as the
//! window's person.

use super::common;

use std::{cell::RefCell, rc::Rc};

use common::{Room, Window, engine, run};
use dioxus::prelude::*;
use dock_model::dockspace::AreaRef;

use crate::studio::Studio;

fn person() -> (Room, Rc<RefCell<Studio>>) {
    let mut room = Room::new(engine(), 0);
    let studio = room.join(1, "Someone");
    room.pump();
    (room, studio)
}

/// Where `kind`'s panel is in the window's dock: none when it isn't open.
fn area_of(window: &mut Window, kind: &str) -> Option<AreaRef> {
    window.does(|screen| {
        let space = screen.dock()?.space();
        let panel = space.of_kind(kind).next()?.id;
        space.locate(panel).map(|(area, _)| area)
    })
}

#[test]
fn each_opens_floating_from_its_command_and_closes_by_it() {
    let (_room, studio) = person();
    let mut window = Window::open_on(studio, None, "Session");
    for (command, kind, drawn) in [
        ("command.toggle_media_bay", "media bay", "data-media-bay"),
        ("command.toggle_fx_bay", "fx bay", "data-fx-bay"),
        ("command.toggle_track_manager", "track manager", "data-track-manager"),
        ("command.toggle_clean_up", "clean up", "data-clean-up"),
        ("command.toggle_routing_matrix", "routing matrix", "data-routing-matrix"),
        ("command.toggle_action_list", "action list", "data-action-list"),
    ] {
        assert_eq!(area_of(&mut window, kind), None, "{kind} isn't open at first");
        window.does(|screen| screen.run_named(command));
        window.settle();
        assert!(
            matches!(area_of(&mut window, kind), Some(AreaRef::Float(_))),
            "{command} opens {kind} floating"
        );
        assert!(window.html().contains(drawn), "{kind} is drawn");
        window.does(|screen| screen.run_named(command));
        window.settle();
        assert_eq!(area_of(&mut window, kind), None, "{command} again closes it");
    }
    assert_eq!(window.does(|screen| screen.refused.peek().clone()), None);
}

#[test]
fn the_track_managers_switch_mutes_the_track_as_the_windows_person() {
    let (_room, studio) = person();
    run(
        &studio,
        track::TrackAction::AddTrack {
            track: track::Track::new(track::TrackId(1), "Vox"),
        },
    )
    .expect("a track");
    let mut window = Window::open_on(studio.clone(), None, "Session");
    window.does(|screen| screen.run_named("command.toggle_track_manager"));
    window.settle();
    assert!(window.html().contains("data-track-row=\"1\""), "the track's row");
    let sent = window.does(|screen| {
        let rows = track_manager::rows(&screen.project.peek(), &[]);
        track_manager::switch(&rows, track_manager::Switch::Mute, track::TrackId(1))
    });
    window.does(|screen| screen.run_actions(sent));
    window.settle();
    assert!(
        studio.borrow().project().mixer.strip(track::TrackId(1)).muted,
        "muted, in the session"
    );
}

/// The Action List's own level: what a person binds to keys. Reads and
/// actions that need more than a name are for scripts and agents.
#[test]
fn the_action_list_lists_what_a_person_binds_and_keeps_the_rest_for_scripts() {
    let bindable = |name: &str| {
        crate::action_list::catalog()
            .into_iter()
            .find(|entry| entry.name == name)
            .map(|entry| entry.bindable)
    };
    assert_eq!(bindable("command.undo"), Some(true));
    assert_eq!(
        bindable("command.recall_screenset"),
        Some(true),
        "a command's arguments come from its binding"
    );
    assert_eq!(bindable("transport.play"), Some(true), "a name is all it needs");
    assert_eq!(bindable("dock.set_split_share"), Some(false), "needs a divider and a share");
    assert_eq!(bindable("key_bindings.list"), Some(false), "a read");
    let listed = crate::action_list::catalog().into_iter().filter(|entry| entry.bindable).count();
    assert!(
        listed > 100 && listed < actions::CATALOG.len() / 2,
        "{listed} of {}",
        actions::CATALOG.len()
    );
}

/// Save from the window (its key, the File menu) is the engine's to do:
/// the window's own copy doesn't save, so it hands it on, as a request
/// from outside goes. Here the engine has no session open to save, and
/// says so in its own words, not the window's "not served".
#[test]
fn save_from_the_window_is_done_by_the_engine() {
    let mut room = Room::new(engine(), 0);
    let studio = room.join(1, "Someone");
    room.pump();
    let mut window = Window::open_on(studio, Some(room.hub.clone()), "Session");
    window.does(|screen| screen.run_named("project_file.save_session"));
    window.settle();
    let said = window.does(|screen| screen.refused.peek().clone()).unwrap_or_default();
    assert!(!said.contains("not served"), "reached the engine: {said}");
}
