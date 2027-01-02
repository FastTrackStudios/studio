//! The toolbars a mode shows: the mode on the track toolbar, changed from
//! its list; the track templates down the left in Organize and Record, none
//! in Mix; a template pressed adds its tracks as one step; Record's pre-
//! and post-roll across the top.

use super::common;

use std::{cell::RefCell, rc::Rc};

use common::{Room, Window, engine};
use dioxus::prelude::*;
use key_bindings::{Command, NewTracks};
use project::{HistoryAction, Project as _, ProjectState};
use track::{Track, TrackId};
use workspace::{ScreensetRef, WindowMode, WorkspaceAction};

use crate::studio::Studio;

/// Cody, with a song of one track, "Click".
fn person() -> (Room, Rc<RefCell<Studio>>) {
    let engine = engine();
    let song = ProjectState::from_parts([Track::new(TrackId(1), "Click")], []);
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    (room, cody)
}

fn set_mode(window: &mut Window, mode: WindowMode) {
    window.does(|screen| screen.run_action(WorkspaceAction::SetMode { mode }.into()));
    window.settle();
}

fn names(studio: &Rc<RefCell<Studio>>) -> Vec<String> {
    studio
        .borrow()
        .project()
        .tracks
        .all()
        .iter()
        .map(|track| track.name.clone())
        .collect()
}

#[test]
fn the_track_templates_show_down_the_left_in_organize_and_record_and_not_in_mix() {
    let (_room, cody) = person();
    let mut window = Window::open_on(cody, None, "Session");
    for (mode, rail) in [
        (WindowMode::Organize, true),
        (WindowMode::Mix, false),
        (WindowMode::Record, true),
        (WindowMode::Edit, false),
    ] {
        set_mode(&mut window, mode);
        assert_eq!(window.does(|screen| *screen.mode.peek()), mode, "the window follows the workspace");
        let html = window.html();
        assert_eq!(html.contains("data-left-toolbar=\"Track templates\""), rail, "{mode:?}");
        assert_eq!(html.contains("data-new-tracks=\"drum_kit\""), rail, "{mode:?}");
        assert!(
            html.contains(&format!("data-mode=\"{}\"", crate::toolbars::mode_label(mode))),
            "{mode:?}: the mode on the track toolbar"
        );
        assert_eq!(
            html.contains("data-roll=\"pre-roll\""),
            mode == WindowMode::Record,
            "{mode:?}: the pre-roll is Record's"
        );
    }
}

#[test]
fn a_template_pressed_adds_its_tracks_at_the_selection_as_one_step() {
    let (_room, cody) = person();
    let mut window = Window::open_on(cody.clone(), None, "Session");
    set_mode(&mut window, WindowMode::Organize);
    window.does(|screen| {
        screen.run_command(Command::CreateNewTracks {
            tracks: NewTracks::DrumKit,
        })
    });
    window.settle();
    assert_eq!(
        names(&cody),
        ["Click", "Drums", "Drum Kit", "Kick", "Snare", "Toms", "Cymbals", "Rooms"]
    );
    let kick = cody
        .borrow()
        .project()
        .tracks
        .all()
        .iter()
        .find(|track| track.name == "Kick")
        .expect("a kick")
        .id;
    assert!(
        cody.borrow().project().mixer.look(kick).color.is_some(),
        "coloured by the golden template"
    );
    // One step: undone once, every track of it goes.
    window.does(|screen| screen.run_action(HistoryAction::Undo.into()));
    window.settle();
    assert_eq!(names(&cody), ["Click"]);
}

fn new_track(window: &mut Window) {
    window.does(|screen| screen.run_named("command.insert_track"));
    window.settle();
}

/// With only the mixer shown there's no row for a new track to be found on:
/// it's selected as it's made all the same, and the next goes under it.
#[test]
fn new_tracks_go_one_under_the_other_with_only_the_mixer_shown() {
    let (_room, cody) = person();
    let mut window = Window::open_on(cody.clone(), None, "Mix");
    let picked = || cody.borrow().timeline().presence.tracks.clone();
    window.does(|screen| {
        let action = timeline::TimelineAction::SelectTracks {
            tracks: vec![TrackId(1)],
            how: timeline::Pick::Only,
        };
        screen.run_action(action.into());
    });
    for new in 2..=4 {
        new_track(&mut window);
        assert_eq!(picked(), [TrackId(new)], "the new one is selected");
    }
    assert_eq!(names(&cody), ["Click", "Track 2", "Track 3", "Track 4"]);
    assert_eq!(window.screen.renders.arrangement.get(), 0, "no arrangement shown");
    // One step each, and what was selected before it is again.
    for before in [3, 2, 1] {
        window.does(|screen| screen.run_action(HistoryAction::Undo.into()));
        window.settle();
        assert_eq!(picked(), [TrackId(before)], "selected as before it was made");
        assert_eq!(names(&cody).len() as u64, before);
    }
}

/// An arrangement shown long after a new track was made leaves the keys
/// alone: they'd be typed into its name.
#[test]
fn an_arrangement_shown_later_doesnt_open_the_new_tracks_name() {
    let (_room, cody) = person();
    let mut window = Window::open_on(cody.clone(), None, "Mix");
    new_track(&mut window);
    common::advance(1_000.0);
    window.tick();
    let edit = WorkspaceAction::RecallScreenset {
        screenset: ScreensetRef::Name("Edit".into()),
    };
    window.does(|screen| screen.run_action(edit.into()));
    window.settle();
    assert!(window.screen.renders.arrangement.get() > 0, "the arrangement is shown");
    assert!(!window.html().contains("data-track-rename"), "no name is being typed");
    // Made with it shown, its name is ready to type.
    new_track(&mut window);
    assert_eq!(names(&cody), ["Click", "Track 2", "Track 3"]);
    assert!(window.html().contains("data-track-rename=\"3\""), "the new one's name is open");
}

/// The same press as an agent sends it (`session do`): the command by name.
#[test]
fn a_template_is_an_action_by_name_and_the_mode_one_too() {
    let (_room, cody) = person();
    let mut window = Window::open_on(cody.clone(), None, "Session");
    let call =
        |json: &str| -> actions::Action { actions::Action::from_value(serde_json::from_str(json).expect("JSON")).expect("an action") };
    window
        .does(|screen| screen.run_request(call(r#"{"action": "workspace.set_mode", "mode": "record"}"#)))
        .expect("the mode set");
    window.settle();
    assert_eq!(window.does(|screen| *screen.mode.peek()), WindowMode::Record);
    assert!(window.html().contains("data-left-toolbar"));
    window
        .does(|screen| screen.run_request(call(r#"{"action": "command.create_new_tracks", "tracks": "bass_guitar"}"#)))
        .expect("the tracks added");
    window.settle();
    assert_eq!(names(&cody), ["Click", "Bass", "Bass Guitar"]);
}

/// Drawn by Blitz: the rail's buttons pressed with the pointer, as a hand
/// does; the pictures in `target/tmp/toolbars`.
pub(super) mod drawn {
    use super::*;
    use crate::screen::{App, Platform, Screen, WindowSize};

    fn never() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
        Box::pin(std::future::pending())
    }

    fn now_ms() -> f64 {
        0.0
    }

    pub(crate) fn drawn(size: (u32, u32), studio: Rc<RefCell<Studio>>, screenset: &str) -> (headless_window::Headless, Screen) {
        let slot = Rc::new(RefCell::new(None));
        let platform = Platform {
            kind: "headless",
            studio,
            hub: None,
            now_ms,
            next_frame: never,
            screen: slot.clone(),
            screenset: screenset.into(),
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
        let _ = window.pixels();
        let screen = slot.borrow().clone().expect("the window made its screen");
        (window, screen)
    }

    pub(crate) fn click(window: &mut headless_window::Headless, selector: &str, at_ms: f64) {
        let at = window.middle(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
        window.down(at, at_ms);
        window.up(at, at_ms + 30.0);
        window.settle(at_ms + 60.0);
        let _ = window.pixels();
    }

    fn picture(window: &mut headless_window::Headless, name: &str) {
        let out = std::path::Path::new(crate::tests::target_tmpdir()).join("toolbars");
        std::fs::create_dir_all(&out).expect("a folder for the pictures");
        headless_window::write_png(&out.join(name), &window.pixels()).expect("pictured");
    }

    /// The bar with the hits' grid and strength lies over the lanes: its
    /// buttons are pressed with the mouse, and the hits selected under it
    /// stay as they are.
    #[test]
    fn the_quantise_bar_is_used_with_the_mouse() {
        use timeline_view_model::hits::{Quantize, Selection};
        let (_room, studio) = person();
        let (mut window, screen) = drawn((1600, 900), studio, "Session");
        let (mut picked, mut settings) = (screen.hit_selection, screen.hit_quantize);
        let hits = Selection {
            ids: vec![editing::EventId::new("kick-1"), editing::EventId::new("kick-2")],
            ..Selection::default()
        };
        window.in_runtime(|| {
            picked.set(hits.clone());
            settings.write().open = true;
        });
        window.settle(100.0);
        let _ = window.pixels();
        click(&mut window, "[data-quantise-grid=8]", 200.0);
        click(&mut window, "[data-quantise-strength=75]", 300.0);
        click(&mut window, "[data-quantise-crossfade=10]", 350.0);
        assert!(window.find("[data-quantise-apply]").is_some());
        assert!(window.find("[data-even-strength=50]").is_some() && window.find("[data-measured-strength]").is_some());
        picture(&mut window, "crossfade.png");
        let now = window.in_runtime(|| (*settings.peek(), picked.peek().clone()));
        let asked = Quantize {
            grid: 8,
            strength: 0.75,
            xfade_ms: Some(10.),
            open: true,
        };
        assert_eq!(now, (asked, hits), "eighths at 75 %, the same hits selected");
        click(&mut window, "[data-quantise-close]", 400.0);
        assert!(!window.in_runtime(|| settings.peek().open), "its cross closes it");
        assert!(window.find("[data-quantise-bar]").is_none());
    }

    #[test]
    fn the_mode_is_changed_on_the_track_toolbar_and_a_rail_button_adds_its_tracks() {
        let (_room, cody) = person();
        let (mut window, screen) = drawn((1600, 900), cody.clone(), "Session");
        assert!(window.find("[data-left-toolbar]").is_none(), "no rail in Edit");
        // The mode's list, from the track toolbar; Organize picked.
        click(&mut window, "[data-mode]", 100.0);
        assert!(window.find("[data-window-menu=mode]").is_some(), "the modes listed under it");
        picture(&mut window, "mode-list.png");
        click(&mut window, "[data-menu-item=Organize]", 200.0);
        assert_eq!(*screen.mode.peek(), WindowMode::Organize);
        let rail = window.find("[data-left-toolbar]").expect("the rail in Organize");
        let tracks = window.find("[data-track-toolbar]").expect("the track toolbar");
        assert!(
            rail.0 + rail.2 <= tracks.0 + 0.5,
            "the rail left of the track panel: {rail:?} {tracks:?}"
        );
        picture(&mut window, "organize.png");
        click(&mut window, "[data-new-tracks=electric_guitar]", 300.0);
        assert_eq!(names(&cody), ["Click", "Guitars", "Electric Guitar"]);
        // Mix: the rail goes, and the arrangement has the room.
        window.in_runtime(|| screen.run_action(WorkspaceAction::SetMode { mode: WindowMode::Mix }.into()));
        window.settle(400.0);
        let _ = window.pixels();
        assert!(window.find("[data-left-toolbar]").is_none(), "no rail in Mix");
        // Record: the pre-roll turned on from the top toolbar counts in.
        window.in_runtime(|| screen.run_action(WorkspaceAction::SetMode { mode: WindowMode::Record }.into()));
        window.settle(500.0);
        let _ = window.pixels();
        click(&mut window, "[data-roll-toggle=pre-roll]", 600.0);
        let recording = cody.borrow().project().recording;
        assert!(recording.pre_roll.on && recording.pre_roll.count_in, "{recording:?}");
        click(&mut window, "[data-roll-longer=post-roll]", 700.0);
        assert_eq!(cody.borrow().project().recording.post_roll.measures, 2.0);
        picture(&mut window, "record.png");
    }

    /// The editor opened with nothing selected was half a window of black.
    #[test]
    fn the_editor_is_one_line_tall_till_a_clip_is_picked() {
        use item::{Item, ItemId};
        let song = ProjectState::from_parts(
            [Track::new(TrackId(1), "Click")],
            [Item::new(ItemId(10), TrackId(1), "audio", 0.0, 60.0)],
        );
        let (_room, _cody, mut window, screen) = super::super::strip_lists::shown_over(song, (1280, 800), "Session");
        let lanes = |window: &headless_window::Headless| window.find("[data-pointer-capture=lanes]").expect("the arrangement").3;
        window.in_runtime(|| {
            let kind = "midi editor".to_owned();
            screen.run_action(workspace::DockAction::TogglePanelKind { kind }.into());
        });
        window.settle(100.0);
        window.settle(120.0);
        picture(&mut window, "editor-with-nothing.png");
        let line = window.find("[data-midi-editor=none]").expect("the editor").3;
        assert!((30.0..=44.0).contains(&line), "one line: {line}");
        let roomy = lanes(&window);
        let pick = |window: &mut headless_window::Headless, items: Vec<ItemId>, at: f64| {
            window.in_runtime(|| {
                let how = timeline::Pick::Only;
                screen.run_action(timeline::TimelineAction::SelectItems { items, how }.into());
            });
            window.settle(at);
            window.settle(at + 20.0);
            let _ = window.pixels();
        };
        pick(&mut window, vec![ItemId(10)], 200.0);
        picture(&mut window, "editor-with-a-clip.png");
        assert!(window.find("[data-midi-editor=none]").is_none(), "the clip's editor");
        let with_a_clip = lanes(&window);
        assert!(with_a_clip < roomy - 100.0, "as tall as it was: {with_a_clip} of {roomy}");
        pick(&mut window, Vec::new(), 300.0);
        assert_eq!(lanes(&window), with_a_clip, "nothing jumps as the selection goes");
    }

    /// How much of the lanes the editor takes when it has its height, at least.
    const AN_EDITOR: f32 = 100.0;

    fn lanes(window: &headless_window::Headless) -> (f32, f32, f32, f32) {
        window.find("[data-pointer-capture=lanes]").expect("the arrangement")
    }

    /// Eight tracks, a long clip on each, and the editor open with nothing in
    /// it if `editor`. A point on a clip where the editor comes to be.
    fn clips_over(editor: bool) -> (Room, Rc<RefCell<Studio>>, headless_window::Headless, (f32, f32)) {
        use item::ItemId;
        let tracks = (1..=8).map(|n| Track::new(TrackId(n), format!("Track {n}")));
        let clips = (1..=8).map(|n| midi_item::MidiItem::new().item(ItemId(n), TrackId(n), 0.0, 60.0));
        let song = ProjectState::from_parts(tracks, clips);
        let (room, cody, mut window, screen) = super::super::strip_lists::shown_over(song, (1280, 800), "Session");
        if editor {
            window.in_runtime(|| {
                let kind = "midi editor".to_owned();
                screen.run_action(workspace::DockAction::TogglePanelKind { kind }.into());
            });
        }
        window.settle(100.0);
        window.settle(120.0);
        assert_eq!(window.find("[data-midi-editor=none]").is_some(), editor);
        let (left, top, wide, high) = lanes(&window);
        (room, cody, window, (left + wide / 2.0, top + high - 150.0))
    }

    /// Two clicks `at` one spot, the window drawn after each. Blitz counts
    /// a double click by the clock on the wall, so whether they were quick
    /// enough to be one.
    fn double_click(window: &mut headless_window::Headless, at: (f32, f32)) -> bool {
        let began = std::time::Instant::now();
        for _ in 0..2 {
            window.down(at, 200.0);
            window.up(at, 200.0);
            window.settle(200.0);
        }
        began.elapsed().as_millis() < 450
    }

    /// Whether the editor has its height within a second and a half.
    fn grows(window: &mut headless_window::Headless, from: f32) -> bool {
        let began = std::time::Instant::now();
        while began.elapsed().as_millis() < 1_500 {
            window.settle(1_000.0);
            if lanes(window).3 < from - AN_EDITOR {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    }

    /// A clip double-clicked with the empty editor open under it: the first
    /// click made the editor grow over the clip, and the second put a note
    /// in it.
    #[test]
    fn a_double_click_on_a_clip_over_the_empty_editor_is_the_clips_both_times() {
        let quick = (0..5).any(|_| {
            let (_room, cody, mut window, at) = clips_over(true);
            let (before, roomy) = (cody.borrow().project().items, lanes(&window).3);
            if !double_click(&mut window, at) {
                return false;
            }
            assert_eq!(cody.borrow().timeline().presence.items.len(), 1, "the clip is selected");
            assert_eq!(cody.borrow().project().items, before, "and nothing in it changed");
            assert!(grows(&mut window, roomy), "the double click over, the editor has its height");
            true
        });
        assert!(quick, "never two clicks within half a second: this computer is too busy");
    }

    /// With the editor shut, the double click opens it with the clip in it:
    /// at its height at once, never one line of "nothing selected" first.
    #[test]
    fn a_double_click_with_the_editor_shut_opens_it_at_its_height() {
        let quick = (0..5).any(|_| {
            let (_room, _cody, mut window, at) = clips_over(false);
            let roomy = lanes(&window).3;
            if !double_click(&mut window, at) {
                return false;
            }
            assert!(window.find("[data-midi-editor=none]").is_none(), "the clip's editor");
            assert!(lanes(&window).3 < roomy - AN_EDITOR, "and at its height");
            true
        });
        assert!(quick, "never two clicks within half a second: this computer is too busy");
    }

    /// A clip pressed and held to be dragged: the editor grew under the hand
    /// half a second on, and the rows moved away from it.
    #[test]
    fn the_editor_doesnt_grow_while_a_clip_is_held() {
        let (_room, _cody, mut window, at) = clips_over(true);
        let roomy = lanes(&window).3;
        window.down(at, 200.0);
        assert!(!grows(&mut window, roomy), "held, everything stays where it is");
        window.up(at, 2_000.0);
        assert!(grows(&mut window, roomy), "let go, the editor has its height");
    }

    /// The rows of the open menu a press on their middle misses.
    fn missed(window: &headless_window::Headless) -> Vec<String> {
        let document = window.document();
        let document = document.borrow();
        let rows = document.query_selector_all("[data-menu-item]").expect("a selector");
        assert!(!rows.is_empty(), "a menu is open");
        let mut missed = Vec::new();
        for id in rows {
            let row = document.get_client_bounding_rect(id).expect("laid out");
            let at = (row.x + row.width / 2.0, row.y + row.height / 2.0);
            let mut under = document.hit(at.0 as f32, at.1 as f32).map(|hit| hit.node_id);
            while let Some(here) = under.filter(|here| *here != id) {
                under = document.get_node(here).and_then(|node| node.parent);
            }
            if under.is_none() {
                missed.push(document.get_node(id).map(|node| node.text_content()).unwrap_or_default());
            }
        }
        missed
    }

    /// With a tall mixer under it in a small window, the arrangement cut its
    /// header's lists off, and a press on a row that wasn't there went to the
    /// effect below.
    #[test]
    fn the_headers_lists_are_whole_over_a_tall_mixer() {
        let (_room, cody) = person();
        let (mut window, screen) = drawn((1280, 560), cody.clone(), "Session");
        click(&mut window, "[data-mode]", 100.0);
        picture(&mut window, "mode-over-the-mixer.png");
        assert_eq!(missed(&window), Vec::<String>::new());
        // A press beside it shuts it, and reaches nothing below.
        let before = cody.borrow().project();
        window.down((1000.0, 500.0), 200.0);
        window.up((1000.0, 500.0), 230.0);
        window.settle(260.0);
        let _ = window.pixels();
        assert!(window.find("[data-window-menu]").is_none(), "shut");
        assert_eq!(cody.borrow().project(), before);
        click(&mut window, "[data-mode]", 1_000.0);
        click(&mut window, "[data-menu-item=Mix]", 1_100.0);
        assert_eq!(*screen.mode.peek(), WindowMode::Mix);
        assert!(window.find("[data-window-menu]").is_none(), "picked, it's gone");

        click(&mut window, "[data-grid]", 2_000.0);
        picture(&mut window, "grid-over-the-mixer.png");
        assert_eq!(missed(&window), Vec::<String>::new());
        click(&mut window, "[data-menu-item=Triplets]", 2_100.0);
        let triplets = timeline::Grid::Note { value: 8, triplet: true };
        assert_eq!(cody.borrow().timeline().view.grid, triplets);
    }
}
