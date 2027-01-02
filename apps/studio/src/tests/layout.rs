//! The window's layout comes from its screensets: every panel fills its
//! place in the dock with no tab strip over it, a screenset is switched by
//! the workspace's action through the one `execute` (or its number key),
//! and a divider dragged stays dragged in its screenset.

use super::common;

use std::{cell::RefCell, rc::Rc};

use crate::{screen, studio::Studio};
use common::{Room, Window, engine};
use dioxus::prelude::*;
use dock_model::dockspace::{Node, Share, Shown};
use workspace::{ScreensetRef, WorkspaceAction};

/// The dock's tab strip, as the kit's `dock` draws it (`host.rs`, `TabStrip`:
/// a row `TABS_H` = 30 px tall).
const TAB_STRIP: &str = "flex:0 0 30px; height:30px;";

/// Every screenset this window shows.
const SHOWN: [&str; 8] = ["Session", "Mix", "Edit", "Collaborate", "Video", "Signal", "MIDI", "Signal Live"];

fn person() -> (Room, Rc<RefCell<Studio>>) {
    let mut room = Room::new(engine(), 0);
    let cody = room.join(1, "Cody");
    room.pump();
    (room, cody)
}

#[test]
fn closing_the_window_releases_its_studio_and_hub() {
    let (studio, hub) = {
        let (room, studio) = person();
        let _window = Window::open(studio.clone(), Some(room.hub.clone()));
        (Rc::downgrade(&studio), Rc::downgrade(&room.hub))
    };
    assert!(studio.upgrade().is_none());
    assert!(hub.upgrade().is_none());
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
    assert!(
        html.contains("data-browser") && html.contains("data-chain"),
        "the chain editor, its browser"
    );
}

fn test_profile(room: &Room, home: &std::path::Path) -> (std::path::PathBuf, signal_performance::Profile) {
    // The starter's scenes with its captures (files only the owner's machine
    // has) unloaded: still there, so the profile is a bass rig as saved
    // (`fill_in` knows a bass chain by them), but nothing reads their files.
    let mut profile = signal_performance::worship_bass("/made/up/captures");
    for lane in profile
        .stacks
        .iter_mut()
        .flat_map(|stack| stack.patches.iter_mut())
        .flat_map(|patch| patch.chain.lanes.iter_mut())
    {
        for block in lane
            .blocks
            .iter_mut()
            .filter(|block| block.kind == signal::BlockKind::Signal("nam".into()))
        {
            block.unloaded = true;
        }
    }
    let saved = home.join("profiles/Worship Bass.json");
    std::fs::create_dir_all(saved.parent().unwrap()).unwrap();
    std::fs::write(&saved, serde_json::to_vec(&profile).unwrap()).unwrap();
    room.hub.borrow_mut().plan_signal_live(crate::signal_live::Plan {
        profile: "Worship Bass".into(),
        home: Some(home.to_owned()),
        foot_controller: false,
        channel: Some(0),
        ..crate::signal_live::Plan::default()
    });
    (saved, profile)
}

/// A click must change the rig page in place, without opening another window.
#[cfg(feature = "window")]
#[test]
fn load_and_unload_refresh_the_same_rig_page() {
    use super::toolbars::drawn::click;
    let (room, person) = person();
    let home = tempfile::tempdir().unwrap();
    test_profile(&room, home.path());
    let platform = common::platform(person, Some(room.hub.clone()), crate::studio::SIGNAL_LIVE);
    let dom = VirtualDom::new(crate::screen::App)
        .with_root_context(platform)
        .with_root_context(screen::WindowSize(1500, 950));
    let mut window = headless_window::Headless::new(dom, (1500, 950), 0.0);
    window.settle(16.0);
    click(&mut window, "[data-signal-load]", 100.0);
    assert!(room.hub.borrow().signal_live_playing().is_some());
    if let Some(path) = std::env::var_os("RIG_PICTURE") {
        headless_window::write_png(std::path::Path::new(&path), &window.pixels()).unwrap();
    }
    assert!(window.find("[data-signal-unload]").is_some(), "Unload in the same window");
    assert!(window.find("[data-signal-load]").is_none());
    click(&mut window, "[data-signal-unload]", 300.0);
    assert!(room.hub.borrow().signal_live_playing().is_none());
    assert!(window.find("[data-signal-load]").is_some());
}

/// Signal Live starts as a controller: showing the screenset puts no rig
/// on the engine (docs/devices-and-modes.md, Products). Load starts the
/// rig (a profile in a made-up Signal home, never the user's): its whole
/// screen drawn, the rig a track of the session whose Signal fx holds the
/// profile's patches. Unload takes the track out again.
#[test]
fn signal_live_is_a_controller_until_load_and_unload_takes_the_rig_off() {
    let (room, cody) = person();
    let home = tempfile::tempdir().expect("a made-up Signal home");
    let (saved, profile) = test_profile(&room, home.path());
    let rig_track = |room: &Room| {
        project::Project::state(&*room.engine.project)
            .tracks
            .all()
            .iter()
            .any(|track| track.name == "Worship Bass")
    };
    let window = Window::open_on(cody.clone(), Some(room.hub.clone()), crate::studio::SIGNAL_LIVE);
    let html = window.html();
    assert!(
        html.contains(r#"data-signal-live="controller""#) && html.contains("data-signal-load"),
        "a controller, offering Load"
    );
    for stack in ["Clean", "Moog", "Crunch", "Drive", "FLAME"] {
        assert!(html.contains(stack), "the profile's {stack}, unplugged");
    }
    assert!(!rig_track(&room), "no rig on the engine until Load");
    assert!(room.hub.borrow().signal_live_playing().is_none());
    room.hub.borrow_mut().load_signal_live().expect("Load starts the rig");
    let window = Window::open_on(cody.clone(), Some(room.hub.clone()), crate::studio::SIGNAL_LIVE);
    let html = window.html();
    let body = html.rsplit("</style>").next().unwrap_or_default();
    assert!(
        html.contains(r#"data-signal-live="screen""#) && html.contains("data-signal-unload"),
        "the rig's screen, offering Unload: {}",
        body.chars().take(3000).collect::<String>()
    );
    let state = project::Project::state(&*room.engine.project);
    let track = state
        .tracks
        .all()
        .iter()
        .find(|track| track.name == "Worship Bass")
        .expect("a track named after the profile");
    let fx = state.effects.chain(effect_chains::Owner::Track(track.id)).expect("its fx");
    assert_eq!(fx.lanes[0].blocks.len(), 1, "one block: its Signal fx");
    assert_eq!(fx.lanes[0].blocks[0].kind, signal::BlockKind::Signal("signal".into()));
    let kept: signal_performance::Profile = serde_json::from_slice(&std::fs::read(&saved).unwrap()).unwrap();
    assert_eq!(kept, profile, "the profile in its home opened as it was, not replaced");
    // The track gone from under it (another song opened): Load starts it again.
    let gone = room.hub.borrow().signal_live_playing().expect("it plays").track;
    project::Project::execute(&*room.engine.project, track::TrackAction::RemoveTrack { id: gone }.into()).expect("removed");
    assert!(room.hub.borrow().signal_live_playing().is_none(), "no rig there");
    room.hub.borrow_mut().load_signal_live().expect("started again");
    assert!(rig_track(&room) && room.hub.borrow().signal_live_playing().is_some());
    room.hub.borrow_mut().unload_signal_live().expect("Unload");
    assert!(!rig_track(&room), "the track Load added, taken out");
    assert!(room.hub.borrow().signal_live_playing().is_none());
    let window = Window::open_on(cody, Some(room.hub.clone()), crate::studio::SIGNAL_LIVE);
    assert!(window.html().contains(r#"data-signal-live="controller""#), "a controller again");
}

/// A patch block that can't be made (a kind no build knows) fails the
/// rig's Load, and the controller says which block, not that it timed out.
#[test]
fn a_rig_that_cant_be_made_says_which_block() {
    let (room, cody) = person();
    let home = tempfile::tempdir().expect("a made-up Signal home");
    let mut profile = signal_performance::worship_bass("/made/up/captures");
    profile.stacks[0].patches[0].chain.lanes[0]
        .blocks
        .push(signal::Block::new("99", signal::BlockKind::Signal("made-up-kind".into())));
    let saved = home.path().join("profiles/Worship Bass.json");
    std::fs::create_dir_all(saved.parent().unwrap()).unwrap();
    std::fs::write(&saved, serde_json::to_vec(&profile).unwrap()).unwrap();
    room.hub.borrow_mut().plan_signal_live(crate::signal_live::Plan {
        profile: "Worship Bass".into(),
        home: Some(home.path().to_owned()),
        foot_controller: false,
        channel: Some(0),
        ..crate::signal_live::Plan::default()
    });
    let window = Window::open_on(cody.clone(), Some(room.hub.clone()), crate::studio::SIGNAL_LIVE);
    assert!(
        !window.html().contains(r#"data-signal-live="unavailable""#),
        "nothing tried before Load"
    );
    let why = room.hub.borrow_mut().load_signal_live().err().expect("the Load failed");
    assert!(why.contains("made-up-kind"), "the block named: {why}");
    let window = Window::open_on(cody, Some(room.hub.clone()), crate::studio::SIGNAL_LIVE);
    let html = window.html();
    assert!(
        html.contains(r#"data-signal-live="controller""#) && html.contains(r#"data-signal-live="unavailable""#),
        "still a controller, saying it didn't start"
    );
    assert!(html.contains("made-up-kind"), "the block named");
    assert!(!html.contains("two seconds"), "not a timeout");
}

/// A window with no engine of its own says why Signal Live can't play.
#[test]
fn signal_live_without_an_engine_here_says_why() {
    let (_room, cody) = person();
    let window = Window::open_on(cody, None, crate::studio::SIGNAL_LIVE);
    let html = window.html();
    assert!(
        html.contains(r#"data-signal-live="unavailable""#) && html.contains("this window has none"),
        "why, said"
    );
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
        // The arrangement alone in the centre: its groups, shut (the
        // editor, FX and mixer one stack along the bottom; the browser,
        // then the inspector against the arrangement, at the left).
        let grouped = holds.centre == "arrangement" && holds.under.is_none() && holds.beside.is_none();
        if grouped {
            wanted.extend(["midi editor", "fx-row", "mixer", "inspector", "browser"]);
            let kind_of = |node: &Node| match node {
                Node::Stack(stack) => stack
                    .tabs
                    .first()
                    .and_then(|id| space.panel(*id))
                    .map(|panel| panel.kind.as_str().to_owned()),
                Node::Split { .. } => None,
            };
            match &space.edges.left.root {
                Some(Node::Split { first, second, share, .. }) => {
                    assert_eq!(
                        (kind_of(first).as_deref(), kind_of(second).as_deref()),
                        (Some("browser"), Some("inspector")),
                        "{name}: the browser outermost, the inspector beside the arrangement"
                    );
                    assert!(
                        matches!(share, Share::Second(_)),
                        "{name}: the inspector keeps its width as the group grows"
                    );
                }
                other => panic!("{name}: the left group is a split: {other:?}"),
            }
        }
        let mut found = kinds.clone();
        found.sort_unstable();
        wanted.sort_unstable();
        assert_eq!(found, wanted, "{name} holds its panels, each once");
        assert!(space.center.is_some(), "{name} has something in the centre");
        let stacks: Vec<_> = space.areas().flat_map(|(_, root)| root.stacks()).collect();
        let behind = if grouped { 2 } else { 0 };
        assert_eq!(
            stacks.iter().map(|stack| stack.tabs.len() - 1).sum::<usize>(),
            behind,
            "{name}: none behind another but the bottom group's"
        );
        assert!(stacks.iter().all(|stack| !stack.tabs.is_empty()), "{name}: no empty place");
        assert_eq!(
            stacks.len(),
            wanted.len() - behind,
            "{name}: a place for each panel (the bottom group's three in one)"
        );
    }
}

/// Ignition (the owner, 2026-12-07): the 3D stage filling the left and
/// the middle, the cue list on the right, no arrangement. This session
/// has no venue paired, so the pane says so over the 2D plot and starts
/// no viewer.
#[test]
fn ignition_shows_the_3d_stage_with_the_cue_list_beside_it_and_no_arrangement() {
    let (room, cody) = person();
    let window = Window::open_on(cody, Some(room.hub.clone()), crate::studio::IGNITION);
    let html = window.html();
    assert!(html.contains("data-stage-3d"), "the 3D stage");
    assert!(html.contains("data-cue-editor"), "the cue list");
    assert!(
        html.find("data-stage-3d") < html.find("data-cue-editor"),
        "the stage left, the cue list right"
    );
    assert!(!html.contains("data-lanes"), "no arrangement");
    assert!(
        html.contains("data-stage-3d=\"unpaired\""),
        "no venue: it says so, and starts no viewer"
    );
    let holds = screen::holds(crate::studio::IGNITION).expect("Ignition");
    assert_eq!(
        (holds.centre, holds.under, holds.beside.map(|(kind, _)| kind)),
        ("3d stage", None, Some("cue editor"))
    );
}

#[test]
fn the_session_opens_on_the_arrangement_alone_with_its_progress_bar_hidden() {
    for name in ["Session", "Collaborate"] {
        let space = screen::layout(screen::holds(name).expect("this window shows it"));
        assert!(
            space.center.as_ref().is_some_and(|centre| centre.stacks().len() == 1),
            "{name}: the arrangement alone, the mixer closed (the owner, 2026-12-15)"
        );
        let mixer = space
            .of_kind("mixer")
            .next()
            .map(|panel| panel.id)
            .expect("{name}: the mixer in its group");
        assert!(
            matches!(
                space.locate(mixer),
                Some((dock_model::dockspace::AreaRef::Edge(dock_model::dockspace::Side::Bottom), _))
            ),
            "{name}: the mixer in the bottom group"
        );
        assert_eq!(
            space.edges.bottom.shown,
            dock_model::dockspace::Shown::Hidden,
            "{name}: hidden until asked for (no rail)"
        );
    }
    let session = screen::layout(screen::holds("Session").expect("Session"));
    assert_eq!(session.of_kind("transport").count(), 1, "the progress bar is there to show");
    assert_eq!(
        session.edges.top.shown,
        dock_model::dockspace::Shown::Hidden,
        "hidden until its switch shows it: an empty session's is only black"
    );
}

#[test]
fn a_screenset_is_switched_by_the_workspace_action_and_its_number() {
    let (_room, cody) = person();
    let mut window = Window::open_on(cody.clone(), None, "Session");
    assert_eq!(shown(&mut window).as_deref(), Some("Session"));
    assert!(
        !window.html().contains("data-transport-panel"),
        "the Session's progress bar is hidden until its switch shows it"
    );

    window.does(|screen| screen.run_action(recall(ScreensetRef::Name("mix".into()))));
    window.settle();
    assert_eq!(shown(&mut window).as_deref(), Some("Mix"));
    assert_eq!(
        cody.borrow().workspace().active().map(|set| set.name.as_str()),
        Some("Mix"),
        "the workspace says what's shown"
    );

    window.does(|screen| screen.run_action(recall(ScreensetRef::Slot(5))));
    window.settle();
    assert_eq!(shown(&mut window).as_deref(), Some("Edit"));
    assert!(!window.html().contains("data-transport-panel"), "Edit has no transport");
    assert_eq!(refused(&mut window), None);
}

/// Performance (slot 1) is the lighting surface under the progress bar.
#[test]
fn performance_is_the_lighting_surface() {
    let (_room, cody) = person();
    let mut window = Window::open_on(cody.clone(), None, "Session");
    window.does(|screen| screen.run_action(recall(ScreensetRef::Slot(1))));
    window.settle();
    assert_eq!(shown(&mut window).as_deref(), Some("Performance"));
    let html = window.html();
    assert!(html.contains("data-surface=\"Lighting\""), "the lighting surface is drawn");
    assert!(html.contains("data-element=\"go\""), "with its GO");
    assert!(
        !html.contains("data-transport-panel"),
        "the progress bar hidden by default (the owner, 2026-12-15)"
    );
}

#[test]
fn a_shipped_screenset_this_window_has_no_panels_for_is_refused_and_nothing_changes() {
    let (_room, cody) = person();
    let mut window = Window::open_on(cody.clone(), None, "Session");
    window.does(|screen| screen.run_action(recall(ScreensetRef::Slot(2))));
    assert_eq!(
        refused(&mut window).as_deref(),
        Some("the Overview screenset isn't in this window yet (the set at a glance)")
    );
    assert_eq!(shown(&mut window).as_deref(), Some("Session"));
    assert_eq!(cody.borrow().workspace().active().map(|set| set.name.as_str()), Some("Session"));
    window.does(|screen| screen.run_action(recall(ScreensetRef::Name("Nowhere".into()))));
    assert!(
        refused(&mut window).is_some_and(|why| why.contains("Nowhere")),
        "no such screenset: the workspace's refusal"
    );
}

#[test]
fn a_dragged_divider_stays_dragged_in_its_screenset() {
    let (_room, cody) = person();
    let mut window = Window::open_on(cody, None, "Session");
    let dock = window.does(|screen| screen.dock().expect("the dock is built"));
    // The divider between the browser and the inspector, dragged to 0.4.
    let split = window.dom.in_runtime(|| match dock.space().edges.left.root {
        Some(Node::Split { id, .. }) => id,
        other => panic!("the Session's left group is a split: {other:?}"),
    });
    window.dom.in_runtime(|| {
        dock.ask(dock_model::intent::DockIntent::Share {
            split,
            share: Share::Ratio(0.4),
        })
    });
    let share = |window: &mut Window| {
        window.dom.in_runtime(|| match dock.space().edges.left.root {
            Some(Node::Split { share, .. }) => share,
            other => panic!("a split: {other:?}"),
        })
    };
    assert_eq!(share(&mut window), Share::Ratio(0.4));
    window.does(|screen| screen.run_action(recall(ScreensetRef::Name("Mix".into()))));
    window.does(|screen| screen.run_action(recall(ScreensetRef::Name("Session".into()))));
    assert_eq!(
        share(&mut window),
        Share::Ratio(0.4),
        "back to the Session, the divider where it was left"
    );
}

/// Mix is the mixer alone: its button pressed there shows the arrangement
/// (it left an empty window), and Mix is still the mixer after it.
#[test]
fn the_mixer_hidden_where_it_is_alone_shows_the_arrangement() {
    let (_room, person) = person();
    let mut window = Window::open_on(person, None, "Mix");
    let dock = window.does(|screen| screen.dock().expect("the dock is built"));
    let shows = |window: &mut Window| window.dom.in_runtime(|| ["arrangement", "mixer"].map(|kind| dock.shows(kind)));
    assert_eq!(shows(&mut window), [false, true]);
    window.does(|screen| screen.toggle_panel("mixer")).expect("it hides");
    assert_eq!(shows(&mut window), [true, false]);
    window.does(|screen| screen.toggle_panel("mixer")).expect("it shows");
    assert_eq!(shows(&mut window), [true, true], "with the arrangement now");
    window.does(|screen| screen.run_action(recall(ScreensetRef::Name("Mix".into()))));
    assert_eq!(shows(&mut window), [false, true], "Mix as it was");
}

/// A desktop that tiles its windows halves this one as another opens; it
/// becomes a laptop's ([`crate::screen`]'s small window) and back, and the
/// arrangement is there all the while. (A panic in a component is caught,
/// and the whole window drawn without its pages.)
#[test]
fn the_arrangement_stays_as_the_window_narrows_and_widens() {
    let (_room, person) = person();
    let mut size = None;
    let mut window = Window::hosted(super::common::platform(person, None, "Session"), |_| {
        let room = Signal::new((1440.0, 900.0));
        provide_context(crate::screen::Viewport(room));
        size = Some(room);
    });
    let mut size = size.expect("the window has a size");
    window.tick();
    let arrangement = |window: &Window| window.html().contains("min-width:0; min-height:0; display:flex;");
    assert!(arrangement(&window), "as it opens: {:.1500}", window.html());
    for width in [720.0, 1440.0, 900.0] {
        window.does(|_| size.set((width, 900.0)));
        window.settle();
        assert!(arrangement(&window), "{width} px wide: {:.1500}", window.html());
    }
}

#[test]
fn a_divider_an_edge_and_the_progress_bar_change_by_named_action_as_session_do_does() {
    let (_room, cody) = person();
    let mut window = Window::open_on(cody, None, "Session");
    let dock = window.does(|screen| screen.dock().expect("the dock is built"));
    let split = window.dom.in_runtime(|| match dock.space().edges.left.root {
        Some(Node::Split { id, .. }) => id,
        other => panic!("the Session's left group is a split: {other:?}"),
    });
    let share: actions::Action = workspace::DockAction::SetSplitShare {
        split: workspace::SplitId(split.to_string()),
        share: workspace::Share::Ratio(0.3),
    }
    .into();
    window.does(|screen| screen.run_action(share));
    assert_eq!(refused(&mut window), None);
    let left = window.dom.in_runtime(|| dock.space().edges.left.root);
    assert!(
        matches!(left, Some(Node::Split { share: Share::Ratio(r), .. }) if (r - 0.3).abs() < 1e-6),
        "{left:?}"
    );
    // The edge's thickness: the workspace's, and the dock on show.
    window.does(|screen| {
        screen.run_action(
            WorkspaceAction::SetEdgeSize {
                side: workspace::Side::Left,
                size: 333.0,
            }
            .into(),
        )
    });
    assert_eq!(window.dom.in_runtime(|| dock.space().edges.left.size), 333.0);
    assert_eq!(cody_edge(&mut window), 333.0, "kept in the workspace too");
    // The progress bar (the top edge): hidden, then shown by the button's action.
    assert_eq!(window.dom.in_runtime(|| dock.space().edges.top.shown), Shown::Hidden);
    let top = window.dom.in_runtime(|| dock.space().edges.top.shown);
    window.does(|screen| screen.run_action(crate::dock_actions::progress_toggled(top).into()));
    assert_eq!(window.dom.in_runtime(|| dock.space().edges.top.shown), Shown::Open);
    // A divider nobody has: refused, nothing changes.
    let nowhere: actions::Action = workspace::DockAction::SetSplitShare {
        split: workspace::SplitId("nowhere".into()),
        share: workspace::Share::Ratio(0.5),
    }
    .into();
    window.does(|screen| screen.run_action(nowhere));
    assert!(
        refused(&mut window).is_some_and(|why| why.contains("nowhere")),
        "{:?}",
        refused(&mut window)
    );
}

fn cody_edge(window: &mut Window) -> f32 {
    window.does(|screen| screen.platform.studio.borrow().workspace().edge(workspace::Side::Left).size)
}

#[test]
fn moving_a_panel_by_name_is_refused_here() {
    let (_room, cody) = person();
    let mut window = Window::open_on(cody, None, "Session");
    let dock = window.does(|screen| screen.dock().expect("the dock is built"));
    let before = window.dom.in_runtime(|| dock.space());
    let panel = before.of_kind("mixer").next().map(|panel| panel.id).expect("a mixer");
    let close: actions::Action = workspace::DockAction::ClosePanel {
        panel: workspace::PanelId(panel.to_string()),
    }
    .into();
    window.does(|screen| screen.run_action(close));
    assert!(
        refused(&mut window).is_some_and(|why| why.contains("screenset")),
        "{:?}",
        refused(&mut window)
    );
    assert_eq!(window.dom.in_runtime(|| dock.space()), before);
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
        dock.ask(dock_model::intent::DockIntent::Chrome {
            stack,
            chrome: dock_model::dockspace::Chrome::Tabs,
        });
    });
    assert_eq!(window.dom.in_runtime(|| dock.space()), before, "no tab strip comes back");
}

#[test]
fn the_window_is_drawn_in_the_theme_the_workspace_names_and_one_it_cant_find_is_refused() {
    let (_room, cody) = person();
    let mut window = Window::open(cody, None);
    let look = |window: &mut Window| window.does(|screen| (screen.look.peek().pack.clone(), screen.look.peek().name.clone()));
    assert_eq!(look(&mut window), ("fts".to_owned(), "console".to_owned()), "the default");
    let set = |pack: &str| -> actions::Action {
        WorkspaceAction::SetTheme {
            theme: Some(workspace::ThemeChoice {
                pack: pack.into(),
                theme: None,
            }),
        }
        .into()
    };
    // No pack by that name (this window has no themes folder): refused,
    // drawn as it was.
    window.does(|screen| screen.run_action(set("nowhere")));
    assert!(
        refused(&mut window).is_some_and(|why| why.contains("nowhere")),
        "{:?}",
        refused(&mut window)
    );
    assert_eq!(look(&mut window).0, "fts");
    window.does(|screen| screen.run_action(set("fts")));
    assert_eq!(look(&mut window), ("fts".to_owned(), "console".to_owned()));
    assert_eq!(refused(&mut window), None);
}

// ── an ultrawide: the mixer beside the arrangement (old Studio's rule) ──

/// The screensets whose arrangement is over the mixer on a desk (Session
/// and Collaborate open without it: the owner, 2026-12-15).
const ARRANGEMENT_OVER_THE_MIXER: [&str; 1] = ["Edit"];

#[test]
fn on_an_ultrawide_the_mixer_is_beside_the_arrangement_at_its_width() {
    for name in ARRANGEMENT_OVER_THE_MIXER {
        let space = screen::wide_layout(screen::holds(name).expect("this window shows it"));
        let Some(Node::Split {
            axis,
            share,
            first,
            second,
            ..
        }) = &space.center
        else {
            panic!("{name}: a split in the centre");
        };
        assert_eq!(
            *axis,
            dock_model::dockspace::Axis::Row,
            "{name}: side by side, the arrangement the full height"
        );
        assert_eq!(
            *share,
            Share::Second(screen::MIXER_BESIDE),
            "{name}: the mixer {} px wide",
            screen::MIXER_BESIDE
        );
        let kind = |node: &Node| {
            let stacks = node.stacks();
            assert_eq!(stacks.len(), 1, "{name}: one panel each side");
            let panel = stacks[0].tabs[0];
            space
                .panels
                .iter()
                .find(|each| each.id == panel)
                .map(|each| each.kind.clone())
                .expect("a panel of the space")
        };
        assert_eq!(
            (kind(first).as_str(), kind(second).as_str()),
            ("arrangement", "mixer"),
            "{name}: the arrangement left, the mixer right"
        );
        let desk = screen::layout(screen::holds(name).unwrap());
        assert_eq!(
            space.of_kind("transport").count(),
            desk.of_kind("transport").count(),
            "{name}: the top as on a desk"
        );
    }
}

#[test]
fn on_an_ultrawide_every_other_screenset_is_as_on_a_desk() {
    for (name, holds) in screen::LAYOUTS {
        if ARRANGEMENT_OVER_THE_MIXER.contains(&name) {
            continue;
        }
        let (wide, desk) = (screen::wide_layout(holds), screen::layout(holds));
        let kinds = |space: &dock_model::dockspace::Dockspace| space.panels.iter().map(|panel| panel.kind.clone()).collect::<Vec<_>>();
        assert_eq!(kinds(&wide), kinds(&desk), "{name}: the same panels");
        let axis = |space: &dock_model::dockspace::Dockspace| match &space.center {
            Some(Node::Split { axis, share, .. }) => Some((*axis, *share)),
            _ => None,
        };
        assert_eq!(axis(&wide), axis(&desk), "{name}: laid out the same");
    }
}

/// The form class the window's dock shows, and whether the shown layout
/// has the mixer beside (a row) or under (a column) the arrangement.
fn class_and_mixer(window: &mut Window) -> (dock_model::screenset::FormClass, Option<dock_model::dockspace::Axis>) {
    window.does(|screen| {
        let dock = screen.dock().expect("the dock is built");
        let class = *dock.class.peek();
        let axis = dock.sets.peek().shown(class).and_then(|space| match &space.center {
            Some(Node::Split { axis, .. }) => Some(*axis),
            _ => None,
        });
        (class, axis)
    })
}

#[test]
fn a_5120_by_1440_window_opens_edit_with_the_mixer_on_the_right() {
    use dock_model::{dockspace::Axis, screenset::FormClass};
    let (_room, cody) = person();
    let mut window = Window::open_sized(cody, None, "Edit", Some((5120, 1440)));
    assert_eq!(class_and_mixer(&mut window), (FormClass::Wide, Some(Axis::Row)));
}

#[test]
fn a_16_by_9_window_keeps_the_mixer_under_the_arrangement() {
    use dock_model::{dockspace::Axis, screenset::FormClass};
    for size in [(1920, 1080), (2560, 1440), (3440, 1440)] {
        let (_room, cody) = person();
        let mut window = Window::open_sized(cody, None, "Edit", Some(size));
        assert_eq!(class_and_mixer(&mut window), (FormClass::Desk, Some(Axis::Column)), "{size:?}");
    }
}

#[test]
fn a_window_with_no_size_given_is_a_desk() {
    use dock_model::{dockspace::Axis, screenset::FormClass};
    let (_room, cody) = person();
    let mut window = Window::open_on(cody, None, "Edit");
    assert_eq!(class_and_mixer(&mut window), (FormClass::Desk, Some(Axis::Column)));
}

#[test]
fn an_ultrawide_switching_screensets_keeps_the_mixer_beside() {
    use dock_model::{dockspace::Axis, screenset::FormClass};
    let (_room, cody) = person();
    let mut window = Window::open_sized(cody, None, "Session", Some((5120, 1440)));
    window.does(|screen| screen.run_action(recall(ScreensetRef::Name("Mix".into()))));
    window.settle();
    assert_eq!(class_and_mixer(&mut window).0, FormClass::Wide);
    window.does(|screen| screen.run_action(recall(ScreensetRef::Name("Edit".into()))));
    window.settle();
    assert_eq!(
        class_and_mixer(&mut window),
        (FormClass::Wide, Some(Axis::Row)),
        "Edit: the mixer beside"
    );
}

/// Drawn: where the mixer and the lanes really are, in a window Blitz lays
/// out (`cargo test -p studio --features showcase --lib layout::`).
#[cfg(feature = "showcase")]
mod drawn {
    use super::*;
    use crate::screen::{App, Platform, WindowSize};

    fn never() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
        Box::pin(std::future::pending())
    }

    fn now_ms() -> f64 {
        0.0
    }

    /// The lanes' box and the mixer's (left, top, width, height) in a
    /// `size` window on Edit, the screenset of the two (Session opens on the
    /// arrangement alone).
    fn boxes(size: (u32, u32)) -> ((f32, f32, f32, f32), (f32, f32, f32, f32)) {
        let (_room, cody) = person();
        let platform = Platform {
            kind: "headless",
            studio: cody,
            hub: None,
            now_ms,
            next_frame: never,
            screen: Rc::new(RefCell::new(None)),
            screenset: "Edit".into(),
            presents: false,
            keeps_time: true,
            themes: None,
            keymaps: None,
            control: None,
            home: None,
        };
        let vdom = VirtualDom::new(App)
            .with_root_context(platform)
            .with_root_context(WindowSize(size.0, size.1));
        let mut window = headless_window::Headless::new(vdom, size, 0.0);
        window.settle(16.0);
        let lanes = window.find("[data-lanes]").expect("the lanes are drawn");
        // The tracks' strips, the master's beside them and its loudness.
        let mixers = window
            .tree()
            .elements
            .iter()
            .filter(|each| each.attr("data-mixer").is_some() || each.attr("data-loudness").is_some())
            .map(|each| each.rect)
            .collect::<Vec<_>>();
        let edge = |of: &dyn Fn(&(f32, f32, f32, f32)) -> f32| mixers.iter().map(of).fold(f32::NEG_INFINITY, f32::max);
        let (left, top) = (-edge(&|each| -each.0), -edge(&|each| -each.1));
        assert!(!mixers.is_empty(), "the mixer is drawn");
        (
            lanes,
            (left, top, edge(&|each| each.0 + each.2) - left, edge(&|each| each.1 + each.3) - top),
        )
    }

    // The lanes' box is as tall as every track (it scrolls in its panel),
    // so the mixer's is what's measured against the window.

    #[test]
    fn at_5120_by_1440_the_mixer_is_right_of_the_lanes_and_the_full_height() {
        let ((lx, ly, lw, _), (mx, my, mw, mh)) = boxes((5120, 1440));
        assert!(mx >= lx + lw - 1.0, "the mixer ({mx}) right of the lanes (ending {})", lx + lw);
        assert!(
            my <= ly,
            "side by side: the mixer from the arrangement's top ({my}), the lanes under its ruler ({ly})"
        );
        assert!(
            mw <= screen::MIXER_BESIDE + 1.0 && mw > screen::MIXER_BESIDE - 40.0,
            "the mixer about {} wide: {mw}",
            screen::MIXER_BESIDE
        );
        assert!(mh > 1300.0, "the mixer the window's height: {mh}");
    }

    #[test]
    fn at_1920_by_1080_the_mixer_is_under_the_lanes() {
        let ((lx, ly, lw, _), (mx, my, mw, mh)) = boxes((1920, 1080));
        assert!(my > ly + 400.0, "the mixer ({my}) under the lanes (from {ly})");
        assert!(mx < lx + lw && lx < mx + mw, "in the same columns");
        assert!(
            mw > 1800.0 && mh < 500.0,
            "the width of the window, under the arrangement: {mw} x {mh}"
        );
    }
}

/// The starter's scenes without their captures (files only his machine
/// has), under another name.
fn made_up_profile(name: &str) -> signal_performance::Profile {
    let mut profile = signal_performance::worship_bass("/made/up/captures");
    profile.name = name.into();
    profile.stacks[0].name = "Session Stack".into();
    for lane in profile
        .stacks
        .iter_mut()
        .flat_map(|stack| stack.patches.iter_mut())
        .flat_map(|patch| patch.chain.lanes.iter_mut())
    {
        lane.blocks.retain(|block| block.kind != signal::BlockKind::Signal("nam".into()));
    }
    profile
}

/// A session whose track holds a profile: Signal Live opens on that track
/// when it's selected (from the mixer or the arrangement), not on a rig
/// of its own (the plan's library has nothing that would start).
#[test]
fn signal_live_opens_on_the_selected_track_whose_fx_holds_a_profile() {
    let (mut room, cody) = person();
    let (track, _) = room
        .engine
        .load_profile(&made_up_profile("Made Up Bass"), None, 0)
        .expect("loaded on a track");
    // What the engine was told directly reaches the windows by the next heartbeat.
    room.heartbeat();
    common::run(
        &cody,
        timeline::TimelineAction::SelectTracks {
            tracks: vec![track],
            how: timeline::Pick::Only,
        },
    )
    .expect("selected");
    let empty = tempfile::tempdir().expect("a library with nothing in it");
    room.hub.borrow_mut().plan_signal_live(crate::signal_live::Plan {
        home: Some(empty.path().to_owned()),
        foot_controller: false,
        ..crate::signal_live::Plan::default()
    });
    let window = Window::open_on(cody, Some(room.hub.clone()), crate::studio::SIGNAL_LIVE);
    let html = window.html();
    assert!(html.contains(r#"data-signal-live="screen""#), "the track's rig, shown");
    assert!(html.contains("Session Stack"), "the session's profile, not the library's");
    assert!(!empty.path().join("profiles").exists(), "the library wasn't touched");
}

/// An agent's pointer finds nothing where an arrangement was: a screenset
/// without one is shown, and it's told so (its signals went with it).
#[test]
fn an_agents_pointer_is_told_the_arrangement_has_gone() {
    let (_room, cody) = person();
    let mut window = Window::open_on(cody, None, "Session");
    let place = |window: &mut Window| {
        window
            .does(|screen| {
                screen.agent_pointer.feed(timeline_view::PointerInput::Place {
                    at: timeline_view_model::pointing::Target::Window { x: 500.0, y: 300.0 },
                })
            })
            .err()
            .map(|why| why.to_string())
    };
    let gone = Some("no arrangement is drawn in this window".to_owned());
    assert_ne!(place(&mut window), gone);
    window.does(|screen| screen.run_action(recall(ScreensetRef::Slot(1))));
    window.settle();
    assert_eq!(shown(&mut window).as_deref(), Some("Performance"));
    assert_eq!(place(&mut window), gone);
}

/// A preset loaded into the rig from the browser: the window draws the
/// edit while it runs, so nothing may still be reading the session.
#[test]
fn a_preset_from_the_browser_changes_the_playing_rig() {
    let (mut room, cody) = person();
    let profile = made_up_profile("Made Up Bass");
    let (track, _) = room.engine.load_profile(&profile, None, 0).expect("loaded on a track");
    room.heartbeat();
    let mut window = Window::open_on(cody, Some(room.hub.clone()), "Mix");
    window.does(|screen| {
        let library = crate::browse::StudioLibrary::new(screen.clone());
        let edit = library.playing_edit(track, profile.clone(), |chain| {
            chain.name = "From The Browser".into();
            Ok(())
        });
        screen.run_action(actions::Action::Effects(edit.expect("a patch plays")));
    });
    room.pump();
    let edited = room.engine.profile_on(track).expect("still a rig");
    let mut patches = edited.stacks.iter().flat_map(|stack| &stack.patches);
    assert!(patches.any(|patch| patch.chain.name == "From The Browser"));
}

/// An edit on the screen is an action of the person who made it: the
/// session (and the engine) hold it, and their undo takes it back.
#[test]
fn an_edit_on_signal_live_is_the_persons_and_their_undo_takes_it_back() {
    let (mut room, cody) = person();
    let profile = made_up_profile("Made Up Bass");
    let (track, _) = room.engine.load_profile(&profile, None, 0).expect("loaded on a track");
    room.heartbeat();
    let started = room.hub.borrow_mut().signal_live_on(track).expect("the track's rig");
    let live = started.live(cody.clone(), || 0.0);
    let mut edited = profile.clone();
    edited.stacks[0].name = "Renamed Here".into();
    live.document.edit(&edited).expect("edited in the session");
    room.pump();
    assert_eq!(room.engine.profile_on(track), Some(edited), "the engine's copy has it");
    common::run(&cody, project::HistoryAction::Undo).expect("Cody undoes his edit");
    room.pump();
    assert_eq!(room.engine.profile_on(track), Some(profile), "taken back");
}

/// A window's copy of the session keeps the profile's promises: the rig's
/// track loaded with `profile`, the screen's service for Cody's window.
fn sessions_profile(profile: signal_performance::Profile) -> std::rc::Rc<dyn signal_performance::ProfileDocument> {
    let (mut room, cody) = person();
    let (track, _) = room.engine.load_profile(&profile, None, 0).expect("loaded on a track");
    room.heartbeat();
    let started = room.hub.borrow_mut().signal_live_on(track).expect("the track's rig");
    started.live(cody, || 0.0).document.clone()
}

signal_performance_conformance::suite!(document, sessions_profile);

/// The session paired with `venue` ("" for none), and `window`'s copy
/// brought up to date.
fn pair(room: &mut Room, window: &mut Window, venue: &str) {
    room.engine
        .execute(studio_engine::EngineAction::Project(
            show::ShowAction::SetShowVenue { venue: venue.into() }.into(),
        ))
        .expect("pairing is the engine's to do");
    for _ in 0..4 {
        room.pump();
        window.tick();
    }
    window.settle();
}

/// The window's copy has the venue the engine has.
fn synced(window: &mut Window, venue: &str) -> bool {
    window.does(|screen| screen.project.peek().show.venue == venue)
}

/// A song switch gives the window a new copy, empty until it syncs: for a
/// moment no venue is paired, then the same one again. The 3D stage keeps
/// its viewer (the same session, never started again) and its live view
/// through it; it never falls back to "no venue".
#[test]
fn a_song_switch_keeps_the_3d_stages_viewer_and_its_view() {
    use architect_process_view::host;
    let (mut room, cody) = person();
    let mut window = Window::open_on(cody, Some(room.hub.clone()), crate::studio::IGNITION);
    pair(&mut room, &mut window, "room138-cbu");
    assert!(synced(&mut window, "room138-cbu"));
    assert!(!window.html().contains("data-stage-3d=\"unpaired\""), "paired: the live view");
    let viewer = host::find(crate::stage_pane::KEY).expect("a viewer for the pane");
    let started = viewer.snapshot().generation;
    for _ in 0..3 {
        // The switch: the copy with no venue a moment, then the song's.
        pair(&mut room, &mut window, "");
        assert!(synced(&mut window, ""));
        let html = window.html();
        assert!(
            html.contains("data-stage-3d") && !html.contains("data-stage-3d=\"unpaired\""),
            "the live view stays while the copy syncs"
        );
        pair(&mut room, &mut window, "room138-cbu");
        let after = host::find(crate::stage_pane::KEY).expect("the viewer");
        assert!(std::sync::Arc::ptr_eq(&viewer, &after), "the same viewer");
        assert_eq!(after.snapshot().generation, started, "never started again");
    }
}

/// The pane's own paint path (the shared importer, a real wgpu device) on
/// the real viewer (`target/debug/visualizer-3d`: `cargo build -p visualizer-3d`)
/// through four song switches, each with the pane's widget made again:
/// every time a newer frame, from the same process. It draws on the GPU:
/// `cargo test -p studio --lib layout:: -- --ignored song_switches`.
#[test]
#[ignore = "draws on the GPU and needs target/debug/visualizer-3d"]
fn song_switches_keep_new_frames_coming_to_the_pane() {
    use architect_process_view::host;
    use std::time::{Duration, Instant};
    let viewer_program = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/visualizer-3d");
    assert!(viewer_program.is_file(), "build it first: cargo build -p visualizer-3d");
    // SAFETY: an ignored test, run alone; nothing else reads it meanwhile.
    unsafe { std::env::set_var(crate::stage_pane::PROGRAM_ENV, &viewer_program) };
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).expect("a GPU");
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("a device");
    let adapter = architect_process_view::gpu::adapter_info(&adapter);
    let (mut room, cody) = person();
    let mut window = Window::open_on(cody, Some(room.hub.clone()), crate::studio::IGNITION);
    pair(&mut room, &mut window, "room138-cbu");
    let viewer = host::find(crate::stage_pane::KEY).expect("a viewer for the pane");
    let pid = viewer.snapshot().pid;
    let mut last = 0;
    for switch in 0..4 {
        // The pane's widget made again, as a rebuilt pane's is.
        let importer = crate::stage_pane::shared_importer(&viewer);
        let until = Instant::now() + Duration::from_secs(180);
        let seq = loop {
            assert!(
                Instant::now() < until,
                "no new frame after switch {switch}: {:?}",
                viewer.snapshot()
            );
            if let Some(frame) = importer.borrow_mut().paint(&device, &queue, &adapter, (320, 200, 1.0))
                && frame.seq > last
            {
                break frame.seq;
            }
            let _ = device.poll(wgpu::PollType::Poll);
            std::thread::yield_now();
        };
        eprintln!("switch {switch}: frame {seq}");
        last = seq;
        pair(&mut room, &mut window, "");
        pair(&mut room, &mut window, "room138-cbu");
        let after = host::find(crate::stage_pane::KEY).expect("the viewer");
        assert!(std::sync::Arc::ptr_eq(&viewer, &after));
        assert_eq!(after.snapshot().pid, pid, "the same process");
    }
    host::end(crate::stage_pane::KEY);
}

// ── X: the mixer shown or hidden, in the window it was pressed in ──

/// X, as the window reports it.
fn x(window: &mut Window) -> bool {
    let chord = crate::keys::chord("x", false, false, false, false).expect("a key");
    let taken = window.does(|screen| screen.key(chord, false, false));
    window.does(|screen| screen.key_up("x", false));
    window.settle();
    taken
}

/// The kinds the shown layout's centre holds, left to right, and its split.
fn centre(window: &mut Window) -> (Vec<String>, Option<(dock_model::dockspace::Axis, Share)>) {
    window.does(|screen| {
        let dock = screen.dock().expect("the dock is built");
        let space = dock.space();
        let Some(node) = &space.center else { return (Vec::new(), None) };
        let kinds = node
            .stacks()
            .iter()
            .flat_map(|stack| stack.tabs.iter())
            .filter_map(|id| space.panel(*id).map(|panel| panel.kind.as_str().to_owned()))
            .collect();
        let split = match node {
            Node::Split { axis, share, .. } => Some((*axis, *share)),
            Node::Stack(_) => None,
        };
        (kinds, split)
    })
}

#[test]
fn x_opens_the_bottom_group_on_the_mixer_and_shuts_it_again() {
    for size in [None, Some((5120, 1440))] {
        let (_room, cody) = person();
        let mut window = match size {
            Some(size) => Window::open_sized(cody, None, "Session", Some(size)),
            None => Window::open_on(cody, None, "Session"),
        };
        let alone = (vec!["arrangement".to_owned()], None);
        assert_eq!(centre(&mut window), alone, "the arrangement alone in the centre");
        assert_eq!(
            bottom(&mut window),
            (Shown::Hidden, Some("midi editor".to_owned())),
            "the group hidden, the editor first"
        );
        assert!(x(&mut window), "X is the profile's");
        assert_eq!(refused(&mut window), None, "served");
        assert_eq!(
            bottom(&mut window),
            (Shown::Open, Some("mixer".to_owned())),
            "X: the group open on the mixer"
        );
        assert_eq!(centre(&mut window), alone, "the centre as it was");
        x(&mut window);
        assert_ne!(bottom(&mut window).0, Shown::Open, "X again: shut");
        assert_eq!(shown(&mut window).as_deref(), Some("Session"), "still the Session screenset");
    }
}

/// The bottom group: whether it shows, and the panel it's on.
fn bottom(window: &mut Window) -> (Shown, Option<String>) {
    window.does(|screen| {
        let dock = screen.dock().expect("the dock is built");
        let space = dock.space();
        let edge = &space.edges.bottom;
        let on = edge
            .root
            .as_ref()
            .and_then(|root| root.stacks().into_iter().next().cloned())
            .and_then(|stack| stack.tabs.get(stack.active).copied())
            .and_then(|id| space.panel(id).map(|panel| panel.kind.as_str().to_owned()));
        (edge.shown, on)
    })
}
