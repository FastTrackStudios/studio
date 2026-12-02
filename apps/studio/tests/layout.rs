//! The window's layout comes from its screensets: every panel fills its
//! place in the dock with no tab strip over it, a screenset is switched by
//! the workspace's action through the one `execute` (or its number key),
//! and a divider dragged stays dragged in its screenset.

mod common;

use std::{cell::RefCell, rc::Rc};

use common::{Room, Window, engine};
use dioxus::prelude::*;
use dock_model::dockspace::{Node, Share};
use studio::{screen, studio::Studio};
use workspace::{ScreensetRef, WorkspaceAction};

/// The dock's tab strip, as the kit's `dock` draws it (`host.rs`, `TabStrip`:
/// a row `TABS_H` = 30 px tall).
const TAB_STRIP: &str = "flex:0 0 30px; height:30px;";

/// Every screenset this window shows.
const SHOWN: [&str; 7] = ["Session", "Mix", "Edit", "Collaborate", "Video", "Signal", "MIDI"];

fn person() -> (Room, Rc<RefCell<Studio>>) {
    let mut room = Room::new(engine(), 0);
    let cody = room.join(1, "Cody");
    room.pump();
    (room, cody)
}

fn recall(screenset: ScreensetRef) -> actions::Action {
    WorkspaceAction::RecallScreenset { screenset }.into()
}

fn shown(window: &mut Window) -> Option<String> {
    window.does(screen::Screen::screenset)
}

fn refused(window: &mut Window) -> Option<String> {
    window.does(|screen| screen.refused.peek().clone())
}

#[test]
fn no_screenset_shows_a_tab_strip() {
    let (_room, cody) = person();
    for screenset in SHOWN {
        let window = Window::open_on(cody.clone(), None, screenset);
        assert!(!window.html().contains(TAB_STRIP), "{screenset} has no tab strip");
    }
}

#[test]
fn the_signal_screenset_shows_the_chain_editor() {
    let (room, cody) = person();
    let window = Window::open_on(cody, Some(room.hub.clone()), "Signal");
    let html = window.html();
    assert!(html.contains("data-browser") && html.contains("data-chain"), "the chain editor, its browser");
}

#[test]
fn the_video_screenset_shows_the_picture_over_the_arrangement() {
    let (room, cody) = person();
    let window = Window::open_on(cody, Some(room.hub.clone()), "Video");
    let html = window.html();
    assert!(html.contains(r#"data-video="panel""#), "the video panel");
    assert!(html.find(r#"data-video="panel""#) < html.find("data-lanes"), "over the arrangement");
}

#[test]
fn each_screenset_holds_its_panels_and_leaves_no_empty_place() {
    for (name, holds) in screen::LAYOUTS {
        let space = screen::layout(holds);
        let kinds: Vec<&str> = space.panels.iter().map(|panel| panel.kind.as_str()).collect();
        let mut wanted = vec![holds.centre];
        wanted.extend(holds.under.map(|(kind, _)| kind));
        wanted.extend(holds.beside.map(|(kind, _)| kind));
        if holds.transport {
            wanted.push("transport");
        }
        let mut found = kinds.clone();
        found.sort_unstable();
        wanted.sort_unstable();
        assert_eq!(found, wanted, "{name} holds its panels, each once");
        assert!(space.center.is_some(), "{name} has something in the centre");
        let stacks: Vec<_> = space.areas().flat_map(|(_, root)| root.stacks()).collect();
        assert!(stacks.iter().all(|stack| stack.tabs.len() == 1), "{name}: one panel in each place, none empty, none behind another");
        assert_eq!(stacks.len(), wanted.len(), "{name}: a place for each panel");
    }
}

#[test]
fn ignition_shows_the_stage_with_the_cue_editor_beside_it_over_the_lighting_timeline() {
    let (room, cody) = person();
    let window = Window::open_on(cody, Some(room.hub.clone()), studio::studio::IGNITION);
    let html = window.html();
    assert!(html.contains("data-stage"), "the stage");
    assert!(html.contains("data-cue-editor"), "the cue editor");
    assert!(html.find("data-stage") < html.find("data-lanes"), "over the arrangement");
}

#[test]
fn the_session_is_old_studios_main_window() {
    let session = screen::layout(screen::holds("Session").expect("this window shows the Session"));
    assert!(matches!(session.center, Some(Node::Split { share: Share::Ratio(share), .. }) if (share - 0.62).abs() < 1e-6), "the arrangement over the mixer at 0.62");
    assert_eq!(session.of_kind("transport").count(), 1, "the progress bar and the transport along the top");
}

#[test]
fn a_screenset_is_switched_by_the_workspace_action_and_its_number() {
    let (_room, cody) = person();
    let mut window = Window::open_on(cody.clone(), None, "Session");
    assert_eq!(shown(&mut window).as_deref(), Some("Session"));
    assert!(window.html().contains("data-transport-panel"), "the Session has the transport (its progress bar; its buttons hidden for now)");

    window.does(|screen| screen.run_action(recall(ScreensetRef::Name("mix".into()))));
    window.settle();
    assert_eq!(shown(&mut window).as_deref(), Some("Mix"));
    assert_eq!(cody.borrow().workspace().active().map(|set| set.name.as_str()), Some("Mix"), "the workspace says what's shown");

    window.does(|screen| screen.run_action(recall(ScreensetRef::Slot(5))));
    window.settle();
    assert_eq!(shown(&mut window).as_deref(), Some("Edit"));
    assert!(!window.html().contains("data-transport-panel"), "Edit has no transport");
    assert_eq!(refused(&mut window), None);
}

#[test]
fn a_shipped_screenset_this_window_has_no_panels_for_is_refused_and_nothing_changes() {
    let (_room, cody) = person();
    let mut window = Window::open_on(cody.clone(), None, "Session");
    window.does(|screen| screen.run_action(recall(ScreensetRef::Slot(1))));
    assert_eq!(
        refused(&mut window).as_deref(),
        Some("the Performance screenset isn't in this window yet (the lighting)")
    );
    assert_eq!(shown(&mut window).as_deref(), Some("Session"));
    assert_eq!(cody.borrow().workspace().active().map(|set| set.name.as_str()), Some("Session"));
    window.does(|screen| screen.run_action(recall(ScreensetRef::Name("Nowhere".into()))));
    assert!(refused(&mut window).is_some_and(|why| why.contains("Nowhere")), "no such screenset: the workspace's refusal");
}

#[test]
fn a_dragged_divider_stays_dragged_in_its_screenset() {
    let (_room, cody) = person();
    let mut window = Window::open_on(cody, None, "Session");
    let dock = window.does(|screen| screen.dock().expect("the dock is built"));
    // The divider between the arrangement and the mixer, dragged to 0.4.
    let split = window.dom.in_runtime(|| match dock.space().center {
        Some(Node::Split { id, .. }) => id,
        other => panic!("the Session's centre is a split: {other:?}"),
    });
    window.dom.in_runtime(|| dock.ask(dock_model::intent::DockIntent::Share { split, share: Share::Ratio(0.4) }));
    let share = |window: &mut Window| {
        window.dom.in_runtime(|| match dock.space().center {
            Some(Node::Split { share, .. }) => share,
            other => panic!("a split: {other:?}"),
        })
    };
    assert_eq!(share(&mut window), Share::Ratio(0.4));
    window.does(|screen| screen.run_action(recall(ScreensetRef::Name("Mix".into()))));
    window.does(|screen| screen.run_action(recall(ScreensetRef::Name("Session".into()))));
    assert_eq!(share(&mut window), Share::Ratio(0.4), "back to the Session, the divider where it was left");
}

#[test]
fn panels_cant_be_arranged_or_given_tabs() {
    let (_room, cody) = person();
    let mut window = Window::open_on(cody, None, "Session");
    let dock = window.does(|screen| screen.dock().expect("the dock is built"));
    let before = window.dom.in_runtime(|| dock.space());
    window.dom.in_runtime(|| {
        dock.set_arranging(true);
        assert!(!dock.arranging(), "holding the arrange key does nothing");
        let stack = before.areas().flat_map(|(_, root)| root.stacks()).next().expect("a stack").id;
        dock.ask(dock_model::intent::DockIntent::Chrome { stack, chrome: dock_model::dockspace::Chrome::Tabs });
    });
    assert_eq!(window.dom.in_runtime(|| dock.space()), before, "no tab strip comes back");
}

#[test]
fn the_window_is_drawn_in_the_theme_the_workspace_names_and_one_it_cant_find_is_refused() {
    let (_room, cody) = person();
    let mut window = Window::open(cody, None);
    let look = |window: &mut Window| window.does(|screen| (screen.look.peek().pack.clone(), screen.look.peek().name.clone()));
    assert_eq!(look(&mut window), ("fts".to_owned(), "console".to_owned()), "the default");
    let set = |pack: &str| -> actions::Action { WorkspaceAction::SetTheme { theme: Some(workspace::ThemeChoice { pack: pack.into(), theme: None }) }.into() };
    // No pack by that name (this window has no themes folder): refused,
    // drawn as it was.
    window.does(|screen| screen.run_action(set("nowhere")));
    assert!(refused(&mut window).is_some_and(|why| why.contains("nowhere")), "{:?}", refused(&mut window));
    assert_eq!(look(&mut window).0, "fts");
    window.does(|screen| screen.run_action(set("fts")));
    assert_eq!(look(&mut window), ("fts".to_owned(), "console".to_owned()));
    assert_eq!(refused(&mut window), None);
}
