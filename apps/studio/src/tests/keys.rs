//! The default profile's keys, in the window, each through the same one
//! `execute` every panel uses: a key goes to `Screen::key` (what the
//! window's key handler calls), the profile says what its binding names (a
//! Studio command, its REAPER id read as one), and that runs as the named
//! actions it asks for now.

use super::common;

use common::{Room, Window, engine};
use dioxus::prelude::*;
use item::{Item, ItemId};
use key_bindings::Context;
use project::{Project, ProjectState};
use timeline::{Pick, TimelineAction};
use track::{Track, TrackAction, TrackId};

fn opened() -> (Room, Window) {
    let engine = engine();
    let song = ProjectState::from_parts(
        [Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")],
        [
            Item::new(ItemId(10), TrackId(1), "audio", 1.0, 2.0),
            Item::new(ItemId(11), TrackId(2), "audio", 2.0, 2.0),
        ],
    );
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let window = Window::open(cody, Some(room.hub.clone()));
    (room, window)
}

/// A key going down, as the window reports it, with Ctrl, Alt and Shift as given.
fn down(window: &mut Window, key: &str, ctrl: bool, alt: bool, shift: bool) -> bool {
    let chord = crate::keys::chord(key, ctrl, alt, shift, false).expect("a key");
    window.does(|screen| screen.key(chord, false, false))
}

/// A key going up.
fn up(window: &mut Window, key: &str) {
    let key = crate::keys::released(key).expect("a key");
    window.does(|screen| screen.key_up(&key, false));
}

/// A key tapped: down, then up.
fn press(window: &mut Window, key: &str, ctrl: bool, alt: bool, shift: bool) -> bool {
    let taken = down(window, key, ctrl, alt, shift);
    up(window, key);
    taken
}

fn refused(window: &mut Window) -> Option<String> {
    window.does(|screen| screen.refused.peek().clone())
}

fn line(window: &mut Window) -> Option<String> {
    window.does(|screen| screen.key_line.peek().clone())
}

fn which_key(window: &mut Window) -> Option<which_key::WhichKey> {
    window.does(|screen| screen.which_key.peek().clone())
}

fn project(window: &Window) -> ProjectState {
    window.screen.studio().borrow().project()
}

fn selected_tracks(window: &Window) -> Vec<TrackId> {
    window.screen.studio().borrow().timeline().presence.tracks.clone()
}

#[test]
fn space_plays_and_stops() {
    let (_room, mut window) = opened();
    assert!(press(&mut window, " ", false, false, false), "space is the profile's");
    assert_eq!(refused(&mut window), None, "the engine took Play");
    assert_eq!(line(&mut window).as_deref(), Some("<space> → Play / Stop"));
}

#[test]
fn ctrl_z_undoes_and_ctrl_shift_z_redoes_this_persons_step() {
    let (_room, mut window) = opened();
    window.does(|screen| {
        screen.run_action(
            TrackAction::RenameTrack {
                id: TrackId(2),
                name: "Bass DI".into(),
            }
            .into(),
        )
    });
    assert_eq!(project(&window).tracks.get(TrackId(2)).expect("bass").name, "Bass DI");

    press(&mut window, "z", true, false, false);
    assert_eq!(
        project(&window).tracks.get(TrackId(2)).expect("bass").name,
        "Bass",
        "Ctrl+Z undid the rename"
    );
    press(&mut window, "Z", true, false, true);
    assert_eq!(
        project(&window).tracks.get(TrackId(2)).expect("bass").name,
        "Bass DI",
        "Ctrl+Shift+Z redid it"
    );
    assert_eq!(refused(&mut window), None);
}

#[test]
fn delete_removes_the_selected_items_as_one_step() {
    let (_room, mut window) = opened();
    window.does(|screen| {
        screen.run_action(
            TimelineAction::SelectItems {
                items: vec![ItemId(10), ItemId(11)],
                how: Pick::Only,
            }
            .into(),
        )
    });
    press(&mut window, "Delete", false, false, false);
    assert!(project(&window).items.all().is_empty(), "both selected items are gone");
    assert!(
        window.screen.studio().borrow().timeline().presence.items.is_empty(),
        "and not selected any more"
    );

    press(&mut window, "z", true, false, false);
    assert_eq!(project(&window).items.all().len(), 2, "one undo brings both back: one step");
}

#[test]
fn plus_and_minus_zoom_this_window() {
    let (_room, mut window) = opened();
    let zoom = |window: &Window| window.screen.studio().borrow().timeline().view.zoom;
    let before = zoom(&window);
    press(&mut window, "+", false, false, true);
    assert_eq!(zoom(&window), before * 1.25, "+ zooms in");
    press(&mut window, "-", false, false, false);
    assert_eq!(zoom(&window), before, "- zooms back out");
}

#[test]
fn j_and_k_step_the_track_selection() {
    let (_room, mut window) = opened();
    assert!(press(&mut window, "j", false, false, false), "j is the profile's");
    assert_eq!(selected_tracks(&window), [TrackId(1)], "none selected: the first");
    press(&mut window, "j", false, false, false);
    assert_eq!(selected_tracks(&window), [TrackId(2)], "j: the next");
    press(&mut window, "j", false, false, false);
    assert_eq!(selected_tracks(&window), [TrackId(2)], "the last stays");
    press(&mut window, "k", false, false, false);
    assert_eq!(selected_tracks(&window), [TrackId(1)], "k: the one before");
    press(&mut window, "J", false, false, true);
    assert_eq!(selected_tracks(&window), [TrackId(1), TrackId(2)], "Shift+J adds the next");
    assert_eq!(refused(&mut window), None);
}

#[test]
fn a_prefix_shows_which_key_until_its_next_key_and_a_stray_key_does_nothing() {
    let (_room, mut window) = opened();
    assert!(press(&mut window, "z", false, false, false), "z opens the zoom group");
    let shown = which_key(&mut window).expect("which-key shows what follows z");
    assert_eq!((shown.typed.as_str(), shown.title.as_str()), ("z", "Zoom"));
    assert!(shown.entries.iter().any(|entry| entry.key == "x"), "z x among them: {shown:?}");
    assert!(
        !press(&mut window, "§", false, false, false),
        "a key no binding has is the window's, not the profile's"
    );
    assert_eq!(which_key(&mut window), None, "and the sequence is gone");
    assert_eq!(refused(&mut window), None);
}

#[test]
fn escape_cancels_a_sequence() {
    let (_room, mut window) = opened();
    press(&mut window, "z", false, false, false);
    assert!(press(&mut window, "Escape", false, false, false), "Escape is taken");
    assert_eq!(which_key(&mut window), None);
    assert_eq!(refused(&mut window), None);
}

#[test]
fn a_held_first_key_keeps_its_group_open() {
    let (_room, mut window) = opened();
    down(&mut window, "z", false, false, false);
    press(&mut window, "x", false, false, false);
    assert!(which_key(&mut window).is_some(), "z still down: its group stays open after z x");
    up(&mut window, "z");
    assert_eq!(which_key(&mut window), None, "z up: gone");
}

#[test]
fn a_key_a_panel_used_is_not_the_profiles_and_a_panel_names_its_context() {
    let (_room, mut window) = opened();
    let chord = crate::keys::chord("j", false, false, false, false).expect("a key");
    assert!(
        !window.does(|screen| screen.key(chord.clone(), false, true)),
        "the arrangement's tool took it"
    );
    assert!(selected_tracks(&window).is_empty(), "so no track was stepped to");
    // In the MIDI editor no panel took it: the keymap's j, which binds no
    // MIDI key of its own, steps the track as everywhere (the old files'
    // `passthrough true`).
    window.does(|screen| screen.key_in(Context::Midi));
    assert!(window.does(|screen| screen.key(chord.clone(), false, false)), "the keymap's j");
    assert_eq!(refused(&mut window), None, "served");
    assert_eq!(selected_tracks(&window).len(), 1, "a track stepped to");
}

/// This window's view of the arrangement, once what a key deferred has run.
fn view_after(window: &mut Window) -> timeline::View {
    for _ in 0..6 {
        window.tick();
    }
    window.screen.studio().borrow().timeline().view.clone()
}

/// The lanes the arrangement drew, as the zoom keys fit them.
fn lanes(window: &Window) -> crate::keys::zoom::Lanes {
    let rows = window.screen.studio().borrow().timeline().view.rows;
    crate::keys::zoom::Lanes::of(&window.geometry(), rows).expect("the lanes are drawn")
}

#[test]
fn z_lists_the_zoom_group_as_studios_own_commands() {
    let (_room, mut window) = opened();
    assert!(press(&mut window, "z", false, false, false));
    let shown = which_key(&mut window).expect("which-key shows what follows z");
    let keys: Vec<&str> = shown.entries.iter().map(|entry| entry.key.as_str()).collect();
    for key in ["f", "h", "r", "s", "t", "u", "v", "x", "z"] {
        assert!(keys.contains(&key), "z {key} listed: {keys:?}");
    }
    assert!(
        shown.entries.iter().all(|entry| entry.available),
        "every zoom key does something here: {shown:?}"
    );
    assert!(
        shown
            .entries
            .iter()
            .all(|entry| !entry.label.starts_with('_') && entry.label.parse::<u32>().is_err()),
        "no REAPER ids: {shown:?}"
    );
}

#[test]
fn z_z_fits_the_whole_song_and_z_z_again_goes_back() {
    let (_room, mut window) = opened();
    let before = view_after(&mut window);
    let width = lanes(&window).width;
    press(&mut window, "z", false, false, false);
    assert!(press(&mut window, "z", false, false, false), "z z is the profile's");
    assert_eq!(refused(&mut window), None);
    assert_eq!(which_key(&mut window), None, "the sequence ran: which-key goes");
    let all = view_after(&mut window);
    assert_eq!(
        (all.zoom, all.scroll),
        ((width / 4.0).clamp(2.0, 4000.0), 0.0),
        "the song (0 to 4 s) across the lanes"
    );
    assert_eq!(
        line(&mut window).as_deref(),
        Some("z z → The whole song, every track (again: back)")
    );
    press(&mut window, "z", false, false, false);
    press(&mut window, "z", false, false, false);
    let back = view_after(&mut window);
    assert_eq!(
        (back.zoom, back.scroll, back.rows),
        (before.zoom, before.scroll, before.rows),
        "again: back"
    );
}

#[test]
fn z_v_fits_every_track_down_and_z_u_goes_back() {
    let (_room, mut window) = opened();
    let before = view_after(&mut window);
    press(&mut window, "z", false, false, false);
    press(&mut window, "v", false, false, false);
    assert_eq!(refused(&mut window), None);
    let fitted = view_after(&mut window);
    assert_eq!(fitted.zoom, before.zoom, "across as it was");
    assert_ne!(fitted.rows, before.rows, "the two tracks fill the lanes: {fitted:?}");
    press(&mut window, "z", false, false, false);
    press(&mut window, "u", false, false, false);
    assert_eq!(view_after(&mut window).rows, before.rows, "z u: the zoom before");
}

#[test]
fn z_then_a_key_not_in_its_group_cancels_and_does_nothing() {
    let (_room, mut window) = opened();
    let before = view_after(&mut window);
    press(&mut window, "z", false, false, false);
    assert!(
        !press(&mut window, "y", false, false, false),
        "z y is no binding: the key is the window's"
    );
    assert_eq!(which_key(&mut window), None, "the sequence is gone");
    assert_eq!(view_after(&mut window), before, "nothing zoomed");
    assert_eq!(refused(&mut window), None);
}

#[test]
fn z_let_go_after_dragging_the_zoom_tool_drops_the_sequence() {
    let (_room, mut window) = opened();
    down(&mut window, "z", false, false, false);
    assert!(which_key(&mut window).is_some());
    let key = crate::keys::released("z").expect("a key");
    window.does(|screen| screen.key_up(&key, true));
    assert_eq!(which_key(&mut window), None, "the zoom tool had z: no sequence");
}

/// Drawn: where the which-key popup sits in a window Blitz lays out
/// (`cargo test -p studio --features showcase --lib keys::drawn`).
#[cfg(feature = "showcase")]
mod drawn {
    use std::{cell::RefCell, rc::Rc};

    use super::*;
    use crate::screen::{App, Platform, Screen, WindowSize};

    fn never() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
        Box::pin(std::future::pending())
    }

    fn now_ms() -> f64 {
        0.0
    }

    /// The song of `opened`, on the Session, in a `size` window drawn by Blitz.
    fn drawn(size: (u32, u32)) -> (Room, headless_window::Headless, Screen) {
        let engine = engine();
        let song = ProjectState::from_parts(
            [Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")],
            [
                Item::new(ItemId(10), TrackId(1), "audio", 1.0, 2.0),
                Item::new(ItemId(11), TrackId(2), "audio", 2.0, 2.0),
            ],
        );
        engine.project.execute_all(song.building_actions()).expect("the song builds");
        let mut room = Room::new(engine, 0);
        let cody = room.join(1, "Cody");
        room.pump();
        let slot = Rc::new(RefCell::new(None));
        let platform = Platform {
            kind: "headless",
            studio: cody,
            hub: None,
            now_ms,
            next_frame: never,
            screen: slot.clone(),
            screenset: "Session".into(),
            presents: false,
            keeps_time: true,
            themes: None,
            keymaps: None,
            control: None,
            home: None,
        };
        let vdom = VirtualDom::new(App)
            .with_root_context(platform)
            .with_root_context(WindowSize(size.0, size.1))
            .with_root_context(crate::screen::DevLines(true));
        let mut window = headless_window::Headless::new(vdom, size, 0.0);
        window.settle(16.0);
        // Painted once: what the panels measure of themselves on their
        // first frame is laid out again only after a paint.
        let _ = window.pixels();
        let screen = slot.borrow().clone().expect("the window made its screen");
        (room, window, screen)
    }

    /// A key tapped, as the window's key handler passes it on.
    fn tap(window: &mut headless_window::Headless, screen: &Screen, key: &str, at_ms: f64) {
        let chord = crate::keys::chord(key, false, false, false, false).expect("a key");
        let released = crate::keys::released(key).expect("a key");
        window.in_runtime(|| {
            screen.key(chord, false, false);
            screen.key_up(&released, false);
        });
        window.settle(at_ms);
        let _ = window.pixels();
    }

    #[test]
    fn while_a_sequence_waits_which_key_floats_in_the_bottom_right_and_nothing_moves() {
        let size = (5120, 1440);
        let (_room, mut window, screen) = drawn(size);
        let lanes = window.find("[data-lanes]").expect("the lanes are drawn");
        let key_line = window.find("[data-testid=key-line]").expect("the key line is there from the start");

        tap(&mut window, &screen, "z", 32.0);
        assert!(window.in_runtime(|| screen.which_key.peek().is_some()), "z waits for its next key");
        let (x, y, w, h) = window.find("[data-testid=which-key]").expect("which-key is drawn");
        let (half_w, half_h) = (size.0 as f32 / 2.0, size.1 as f32 / 2.0);
        assert!(w > 200.0 && h > 40.0, "a card, not a line: {w} x {h}");
        assert!(x >= half_w && y >= half_h, "in the bottom-right quarter: at {x}, {y}");
        assert!(
            x + w <= size.0 as f32 && y + h <= size.1 as f32,
            "inside the window: to {}, {}",
            x + w,
            y + h
        );
        assert_eq!(
            window.find("[data-lanes]"),
            Some(lanes),
            "the arrangement's lanes didn't move or shrink"
        );

        let picture = window.pixels();
        assert_eq!(window.find("[data-lanes]"), Some(lanes), "nor once painted");
        let still = std::path::Path::new(crate::tests::target_tmpdir()).join("which-key.png");
        std::fs::write(&still, showcase_kit::film::png(&picture)).expect("the still is written");

        // Escape: the popup goes. Then a key that runs without zooming (j
        // selects a track): the key line says what it did, and still
        // nothing moves.
        tap(&mut window, &screen, "Escape", 48.0);
        assert!(
            window.in_runtime(|| screen.which_key.peek().is_none()),
            "Escape cancelled the sequence"
        );
        tap(&mut window, &screen, "j", 64.0);
        assert!(window.in_runtime(|| screen.key_line.peek().is_some()), "the key line says what ran");
        assert_eq!(window.find("[data-lanes]"), Some(lanes), "the key line showing moved nothing");
        assert_eq!(
            window.find("[data-testid=key-line]"),
            Some(key_line),
            "the key line where it was, as tall"
        );
    }
}

#[test]
fn a_value_controls_mouse_binding_changed_by_action_is_the_windows_at_once() {
    let (_room, mut window) = opened();
    let fine = |window: &mut Window, held: value_drag::Held| window.does(|screen| screen.values.drag(value_drag::Place::MixerFader, held));
    assert_eq!(
        fine(&mut window, value_drag::Held::SHIFT),
        Some(value_drag::Does::AdjustFine),
        "the factory's"
    );
    let ctrl = key_bindings::Modifiers {
        ctrl: true,
        ..key_bindings::Modifiers::default()
    };
    let bind = key_bindings::KeyAction::BindMouse {
        binding: key_bindings::MouseBinding {
            place: "mixer.fader".into(),
            held: ctrl,
            does: "drag.adjust_fine".into(),
        },
    };
    window.does(|screen| screen.change_keys(bind));
    assert_eq!(refused(&mut window), None);
    assert_eq!(
        fine(&mut window, value_drag::Held::CTRL),
        Some(value_drag::Does::AdjustFine),
        "yours, straight away"
    );
    let tempo = key_bindings::KeyAction::UnbindMouse {
        place: "title.tempo.double_click".into(),
        held: key_bindings::Modifiers::default(),
    };
    window.does(|screen| screen.change_keys(tempo));
    assert_eq!(
        window.does(|screen| screen.values.double_click(value_drag::Place::TitleTempo, value_drag::Held::NONE)),
        None,
        "a double click taken away"
    );
    assert_eq!(
        window.does(|screen| screen.values.drag(value_drag::Place::TitleTempo, value_drag::Held::NONE)),
        Some(value_drag::Does::Adjust),
        "its drag stays"
    );
}

#[test]
fn a_midi_editor_mouse_binding_changed_by_action_is_the_editors_at_once() {
    use midi_editor_view::model::gesture::Mods;
    use midi_editor_view::model::mouse::{Does, Place};
    let (_room, mut window) = opened();
    let plain_drag = |window: &mut Window| window.does(|screen| screen.midi_mouse.0.borrow().1.find(Place::Note, Mods::default()));
    assert_eq!(plain_drag(&mut window), Some(Does::MoveNote), "the factory's");
    let bind = key_bindings::KeyAction::BindMouse {
        binding: key_bindings::MouseBinding {
            place: "midi.note".into(),
            held: key_bindings::Modifiers::default(),
            does: "midi.copy_note".into(),
        },
    };
    window.does(|screen| screen.change_keys(bind));
    assert_eq!(refused(&mut window), None);
    assert_eq!(plain_drag(&mut window), Some(Does::CopyNote), "yours, straight away");
    let listed = window.does(|screen| screen.mouse_rows());
    assert!(
        listed.iter().any(|row| row.place == "midi.note" && row.does == "midi.copy_note"),
        "and listed with every surface's"
    );
    assert_eq!(
        window.does(|screen| screen.values.drag(value_drag::Place::MixerFader, value_drag::Held::NONE)),
        Some(value_drag::Does::Adjust),
        "the other surfaces' maps as they were"
    );
}

/// `z` held in the arrangement is the zoom tool until it's let go (a held
/// binding, `arrangement.arm_tool`), and still starts the zoom group.
#[test]
fn z_held_arms_the_zoom_tool_until_its_let_go_and_starts_the_zoom_group() {
    let (_room, mut window) = opened();
    window.settle();
    let in_arrangement = |window: &mut Window, key: &str| {
        let chord = crate::keys::chord(key, false, false, false, false).expect("a key");
        window.does(|screen| {
            screen.key_in(Context::Main);
            screen.key(chord, false, false)
        })
    };
    assert_eq!(
        window.does(|screen| screen.agent_pointer.armed()).as_deref(),
        Some(timeline_view_model::tools::ARRANGE)
    );
    assert!(in_arrangement(&mut window, "z"), "the window took it");
    assert_eq!(
        window.does(|screen| screen.agent_pointer.armed()).as_deref(),
        Some(timeline_view_model::tools::ZOOM),
        "held: the zoom tool"
    );
    assert!(which_key(&mut window).is_some(), "and the zoom group is open");
    up(&mut window, "z");
    assert_eq!(
        window.does(|screen| screen.agent_pointer.armed()).as_deref(),
        Some(timeline_view_model::tools::ARRANGE),
        "let go: the arrangement's own"
    );
    let refused = window.does(|screen| {
        screen.run_request(
            timeline::ArrangementAction::ArmTool {
                tool: "fts.nothing".into(),
            }
            .into(),
        )
    });
    assert!(refused.is_err(), "no such tool: {refused:?}");
}

#[test]
fn monitor_keys_change_only_the_device() {
    let (room, mut window) = opened();
    let current = || room.hub.borrow().engine().device_settings().output.monitor;
    let before = current();
    for key in ["m", "d", "x"] {
        assert!(press(&mut window, key, true, true, false));
        let after = current();
        match key {
            "m" => assert_eq!(after.mode, audio_device::ListenMode::Mono),
            "d" => assert!(after.dim),
            _ => assert!(after.cut),
        }
        assert!(press(&mut window, key, true, true, false));
        assert_eq!(current(), before);
    }
}

/// `key` held: down, then `repeats` more as the keyboard sends them.
fn hold(window: &mut Window, key: &str, repeats: usize) {
    down(window, key, true, false, false);
    for _ in 0..repeats {
        window.tick();
        let chord = crate::keys::chord(key, true, false, false, false).expect("a key");
        assert!(window.does(|screen| screen.key(chord, true, false)));
    }
}

/// Until every nudge asked for has landed.
fn landed(window: &mut Window) {
    for _ in 0..2_000 {
        window.tick();
        if window.does(|screen| screen.still_working().0) == 0 {
            window.tick();
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the nudges landed");
}

fn at(window: &Window, id: u64) -> f64 {
    (project(window).items.get(ItemId(id)).expect("the item").position * 1_000.0).round()
}

fn listed(window: &Window) -> usize {
    window.screen.studio().borrow().steps().len()
}

#[test]
fn held_nudges_coalesce() {
    let (_room, mut window) = opened();
    let pick = TimelineAction::SelectItems {
        items: vec![ItemId(10)],
        how: Pick::Only,
    };
    window.does(|screen| screen.run_action(pick.into()));
    let before = listed(&window);
    hold(&mut window, "ArrowRight", 9);
    up(&mut window, "ArrowRight");
    landed(&mut window);
    assert_eq!((at(&window, 10), listed(&window)), (1_010.0, before + 1), "ten nudges, one step");

    // Tapped twice more: a step a tap.
    for _ in 0..2 {
        press(&mut window, "ArrowRight", true, false, false);
        landed(&mut window);
    }
    assert_eq!((at(&window, 10), listed(&window)), (1_012.0, before + 3));
    for (left, words) in [(1_011.0, "a tap"), (1_010.0, "the other"), (1_000.0, "all that was held")] {
        press(&mut window, "z", true, false, false);
        landed(&mut window);
        assert_eq!(at(&window, 10), left, "{words}");
    }
    assert_eq!(refused(&mut window), None);
}

/// Another key while the nudge's is still down, and a window that lost the
/// keyboard before it came up: each ends the step.
#[test]
fn a_nudge_ends_at_another_key_or_when_its_key_is_heard_no_more() {
    let (_room, mut window) = opened();
    let pick = TimelineAction::SelectItems {
        items: vec![ItemId(10)],
        how: Pick::Only,
    };
    window.does(|screen| screen.run_action(pick.into()));
    hold(&mut window, "ArrowRight", 4);
    press(&mut window, "Delete", false, false, false);
    landed(&mut window);
    assert!(project(&window).items.get(ItemId(10)).is_none());
    press(&mut window, "z", true, false, false);
    landed(&mut window);
    assert_eq!(at(&window, 10), 1_005.0, "the delete alone");
    press(&mut window, "z", true, false, false);
    landed(&mut window);
    assert_eq!(at(&window, 10), 1_000.0);

    window.does(|screen| {
        screen.run_action(
            TimelineAction::SelectItems {
                items: vec![ItemId(10)],
                how: Pick::Only,
            }
            .into(),
        )
    });
    hold(&mut window, "ArrowRight", 4);
    for _ in 0..100 {
        window.tick();
    }
    landed(&mut window);
    let rename = TrackAction::RenameTrack {
        id: TrackId(2),
        name: "Bass DI".into(),
    };
    window.does(|screen| screen.run_action(rename.into()));
    window.does(|screen| screen.run_action(project::HistoryAction::Undo.into()));
    landed(&mut window);
    assert_eq!(at(&window, 10), 1_005.0, "the rename alone");
}
