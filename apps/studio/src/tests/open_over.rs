//! Whatever is open over the window keeps the keys that edit: with a clip
//! picked and the focus still in the arrangement, no key reaches it under a
//! menu, a dialog or a floating window. Space still plays, Escape shuts what
//! is open, and after it the same key deletes the clip.

use super::common::Room;
use super::strip_lists::{press_by_mouse, settle, shown_over};
use super::toolbars::drawn::click;

use std::{cell::RefCell, rc::Rc};

use components::Covers;
use dioxus::prelude::*;
use headless_window::Headless;
use item::ItemId;
use project::ProjectState;
use timeline_view::PointerInput;
use timeline_view_model::pointing::Target;
use track::{Track, TrackId};

use crate::screen::Screen;
use crate::studio::Studio;

const CLIP: ItemId = ItemId(10);

/// The keys that edit clips. `ctrl+v` has a clip to paste: one was copied.
const EDITS: [&str; 9] = [
    "Backspace",
    "Delete",
    "ctrl+a",
    "ctrl+x",
    "ctrl+v",
    "ctrl+d",
    "d",
    "s",
    "ctrl+Backspace",
];

/// `screenset` with two tracks and a clip on each, the first as long as the
/// view, picked and copied.
fn picked(screenset: &str) -> (Room, Rc<RefCell<Studio>>, Headless, Screen) {
    let song = ProjectState::from_parts(
        [Track::new(TrackId(1), "Kick"), Track::new(TrackId(2), "Verb")],
        [
            item::Item::new(CLIP, TrackId(1), "audio", 0.0, 600.0),
            item::Item::new(ItemId(11), TrackId(2), "audio", 1.0, 2.0),
        ],
    );
    let (room, cody, mut window, screen) = shown_over(song, (1600, 1100), screenset);
    if screenset == "Edit" {
        press_by_mouse(&mut window, &screen, "t=2,track=1", 100.0);
    } else {
        let items = vec![CLIP];
        window.in_runtime(|| {
            screen.run_action(
                timeline::TimelineAction::SelectItems {
                    items,
                    how: timeline::Pick::Only,
                }
                .into(),
            )
        });
    }
    assert_eq!(clips(&cody).1, [CLIP], "picked");
    window.press("ctrl+c", 250.0);
    settle(&mut window, 260.0);
    (room, cody, window, screen)
}

/// A press on the first clip where what's open (`inside`) isn't over it.
fn press_beside(window: &mut Headless, screen: &Screen, inside: &str, at_ms: f64) {
    let (x, _, wide, _) = window.find(inside).expect("open");
    let clear = (1..600).map(|n| format!("t={},track=1", f64::from(n) / 2.0)).find(|words| {
        let at = Target::parse(words).expect("a target");
        let there = window
            .in_runtime(|| crate::control::point_in(screen, PointerInput::Place { at }))
            .expect("on the lane");
        let across = there["at"][0].as_f64().expect("a point") as f32;
        across < x - 20.0 || (across > x + wide + 20.0 && across < 1_580.0)
    });
    press_by_mouse(window, screen, &clear.expect("some of the clip is beside it"), at_ms);
}

/// The clips there are, and those picked.
fn clips(cody: &Rc<RefCell<Studio>>) -> (Vec<item::Item>, Vec<ItemId>) {
    let studio = cody.borrow();
    let picked = studio.timeline().presence.items.clone();
    (studio.project().items.all().to_vec(), picked)
}

/// Every key of [`EDITS`] with `what` open: those that changed the clips or
/// shut it.
fn edited(what: &str, cody: &Rc<RefCell<Studio>>, window: &mut Headless, screen: &Screen, at_ms: f64) -> Vec<String> {
    let mut wrong = Vec::new();
    for (n, key) in EDITS.into_iter().enumerate() {
        let (before, covers) = (clips(cody), screen.over.covers());
        let at = at_ms + 40.0 * n as f64;
        assert!(window.press(key, at));
        settle(window, at + 5.0);
        if clips(cody) != before {
            wrong.push(format!("{key} went past {what}"));
        }
        if screen.over.covers() != covers {
            wrong.push(format!("{key} shut {what}"));
        }
    }
    wrong
}

/// What Space ran, as the window says it (no engine plays here).
fn space(window: &mut Headless, screen: &Screen, at_ms: f64) -> Option<String> {
    let mut said = screen.key_line;
    window.in_runtime(|| said.set(None));
    window.press("space", at_ms);
    settle(window, at_ms + 5.0);
    window.in_runtime(|| said.peek().clone())
}

const PLAYED: &str = "<space> → Play / Stop";

type Opens = fn(&mut Headless, &Screen, f64);

/// What opens over the window, how, and whether Space plays with it open (a
/// dialog's field or button takes it).
const KINDS: [(&str, Opens, bool); 15] = [
    (
        "a track header's routing menu",
        |window, screen, at| press_by_mouse(window, screen, "tcp:1@routing", at),
        true,
    ),
    (
        "a track's menu",
        |window, screen, at| right_press(window, screen, "tcp:1@number", at),
        true,
    ),
    ("the grid's menu", |window, _, at| click(window, "[data-grid]", at), true),
    ("the mode's list", |window, _, at| click(window, "[data-mode]", at), true),
    (
        "the effects to add",
        |window, _, at| click(window, "[data-fx-add=Track(TrackId(1))]", at),
        true,
    ),
    ("the lights' menu", |window, screen, _| on(window, screen.lights_menu), true),
    ("the mode selector's menu", |window, screen, _| on(window, screen.link_menu), true),
    ("the monitor's controls", |window, screen, _| on(window, screen.monitor_open), true),
    (
        "Settings",
        |window, screen, _| {
            let mut drawer = screen.settings_drawer;
            window.in_runtime(|| drawer.set(Some(crate::settings::Section::Audio)));
        },
        true,
    ),
    (
        "the Render window",
        |window, screen, _| {
            let mut sheet = screen.render_sheet;
            window.in_runtime(|| sheet.write().open = true);
        },
        false,
    ),
    (
        "a folder to choose",
        |window, screen, _| window.in_runtime(|| screen.choose_project()),
        false,
    ),
    ("the alignment", |window, screen, _| on(window, screen.align), false),
    (
        "the master's loudness",
        |window, screen, _| on(window, screen.master_history),
        false,
    ),
    (
        "what to do with unsaved changes",
        |window, screen, _| {
            let mut closing = screen.closing;
            window.in_runtime(|| closing.set(Some(crate::closing::Prompt::Ask)));
        },
        false,
    ),
    (
        "a drive almost full",
        |window, screen, _| {
            let mut low = screen.low_space;
            window.in_runtime(|| low.set(Some(20)));
        },
        false,
    ),
];

/// The same of a mixer strip, for a window with room for whole strips.
const STRIPS: [(&str, Opens, bool); 2] = [
    (
        "a strip's routing list, with a field to type in",
        |window, screen, at| press_by_mouse(window, screen, "mixer.routing[track=Kick]", at),
        true,
    ),
    (
        "a strip's sends, a plain list",
        |window, screen, at| press_by_mouse(window, screen, "mixer.sends[track=Kick]", at),
        true,
    ),
];

fn on(window: &mut Headless, mut open: Signal<bool>) {
    window.in_runtime(|| open.set(true));
}

fn right_press(window: &mut Headless, screen: &Screen, target: &str, at_ms: f64) {
    let input = PointerInput::Press {
        at: Target::parse(target).expect("a target"),
        held: tool::Held::NONE,
        button: tool::Button::Right,
        clicks: 1,
    };
    window.in_runtime(|| crate::control::point_in(screen, input)).expect("pressed");
    settle(window, at_ms);
}

/// What's wrong with `kinds` opened one after another: a key that edited or
/// shut one, Space that didn't play, Escape that left it open.
fn faults(kinds: &[(&str, Opens, bool)], cody: &Rc<RefCell<Studio>>, window: &mut Headless, screen: &Screen) -> Vec<String> {
    let mut wrong = Vec::new();
    for (n, (what, open, plays)) in kinds.iter().enumerate() {
        let at = 1_000.0 + 2_000.0 * n as f64;
        open(window, screen, at);
        settle(window, at + 200.0);
        if screen.over.covers() != Some(Covers::Menu) {
            wrong.push(format!("{what} isn't open"));
            continue;
        }
        wrong.extend(edited(what, cody, window, screen, at + 300.0));
        if *plays && space(window, screen, at + 900.0).as_deref() != Some(PLAYED) {
            wrong.push(format!("Space did nothing with {what} open"));
        }
        // A field in it has the first.
        for more in 0..3 {
            if screen.over.covers().is_some() {
                window.key("Escape", at + 1_200.0 + 100.0 * f64::from(more));
                settle(window, at + 1_250.0 + 100.0 * f64::from(more));
            }
        }
        if screen.over.covers().is_some() {
            wrong.push(format!("Escape left {what} open"));
            window.in_runtime(|| screen.over.close_menu());
            settle(window, at + 1_900.0);
        }
    }
    wrong
}

#[test]
fn no_key_edits_the_song_under_a_menu_or_a_dialog() {
    let (_room, cody, mut window, screen) = picked("Edit");
    assert_eq!(faults(&KINDS, &cody, &mut window, &screen), [""; 0]);
    assert_eq!(clips(&cody).1, [CLIP], "the clip is picked still");
    window.key("Backspace", 90_000.0);
    settle(&mut window, 90_010.0);
    let left: Vec<ItemId> = clips(&cody).0.iter().map(|clip| clip.id).collect();
    assert_eq!(left, [ItemId(11)], "with nothing open it deletes the clip picked all along");
}

#[test]
fn no_key_edits_the_song_under_a_strips_list() {
    let (_room, cody, mut window, screen) = picked("Mix");
    assert_eq!(faults(&STRIPS, &cody, &mut window, &screen), [""; 0]);
    assert_eq!(clips(&cody).1, [CLIP], "the clip is picked still");
}

/// An effect's window, and a tool's in the corner: in front as they open and
/// after a press in them, and out of the way after one in the arrangement,
/// though they stay open.
#[test]
fn a_floating_window_keeps_the_editing_keys_until_the_arrangement_is_pressed() {
    let snapshots: Opens = |window, screen, _| on(window, screen.versions);
    let effect: Opens = |window, _, at| {
        click(window, "[data-fx-add=Track(TrackId(1))]", at);
        click(window, "[data-menu-item=EQ]", at + 100.0);
    };
    for (what, open, inside) in [
        ("an effect's window", effect, "[data-effect-window=1]"),
        ("the mix snapshots", snapshots, "[data-mix-versions]"),
    ] {
        let (_room, cody, mut window, screen) = picked("Edit");
        open(&mut window, &screen, 400.0);
        settle(&mut window, 700.0);
        assert_eq!(screen.over.covers(), Some(Covers::Window), "{what} is in front");
        assert_eq!(clips(&cody).1, [CLIP], "{what}: the clip is picked still");
        assert_eq!(edited(what, &cody, &mut window, &screen, 800.0), [""; 0]);
        assert_eq!(space(&mut window, &screen, 1_300.0).as_deref(), Some(PLAYED), "with {what} open");

        press_beside(&mut window, &screen, inside, 1_600.0);
        assert_eq!(screen.over.covers(), None, "the arrangement was pressed beside {what}");
        assert!(window.find(inside).is_some(), "{what} is open still");
        window.key("Backspace", 1_900.0);
        settle(&mut window, 1_910.0);
        assert_eq!(clips(&cody).0.len(), 1, "the clip pressed is deleted beside {what}");
        window.press("ctrl+z", 2_000.0);
        settle(&mut window, 2_010.0);
        assert_eq!(clips(&cody).0.len(), 2);

        let (x, y, wide, _) = window.find(inside).expect("open still");
        window.down((x + wide / 2.0, y + 6.0), 2_200.0);
        window.up((x + wide / 2.0, y + 6.0), 2_260.0);
        settle(&mut window, 2_300.0);
        assert_eq!(screen.over.covers(), Some(Covers::Window), "{what} was pressed");
        assert_eq!(edited(what, &cody, &mut window, &screen, 2_400.0), [""; 0]);
        window.key("Escape", 3_000.0);
        settle(&mut window, 3_010.0);
        assert_eq!((screen.over.covers(), window.find(inside)), (None, None), "Escape shuts {what}");
    }
}

/// Two windows of one app: a name being typed in one leaves the other's keys
/// alone, and has its own window's for itself.
#[test]
fn a_name_typed_in_one_window_leaves_another_windows_keys_alone() {
    let (_first, sam, mut typed_in, its) = picked("Mix");
    typed_in.in_runtime(|| its.run_command(key_bindings::Command::MixVersions));
    settle(&mut typed_in, 300.0);
    click(&mut typed_in, "[data-version-name]", 400.0);
    settle(&mut typed_in, 420.0);
    let (_second, cody, mut other, _screen) = picked("Edit");

    let as_they_were = clips(&cody).0;
    other.key("Backspace", 500.0);
    settle(&mut other, 520.0);
    assert!(
        clips(&cody).0.iter().all(|item| item.id != CLIP),
        "deleted, with a name typed elsewhere"
    );
    other.press("ctrl+z", 600.0);
    settle(&mut other, 620.0);
    assert_eq!(clips(&cody).0, as_they_were, "and undone");

    let its_clips = clips(&sam).0;
    typed_in.key("Backspace", 700.0);
    typed_in.press("ctrl+z", 800.0);
    settle(&mut typed_in, 820.0);
    assert_eq!(clips(&sam).0, its_clips, "the name's own keys edit no clip");
}

/// The next menu too: what's drawn over the whole window, and is shut from
/// there, says it's open where the window's keys are asked for.
#[test]
fn what_is_drawn_over_the_whole_window_says_it_is_open() {
    fn sources(folder: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(folder).expect("a source folder").flatten() {
            let at = entry.path();
            if at.is_dir() {
                sources(&at, found);
            } else if at.extension().is_some_and(|kind| kind == "rs") {
                found.push(at);
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for folder in [
        "apps/studio/src",
        "features/project/timeline/timeline-view/src",
        "features/project/mixer/mixer-view/src",
        "features/items/audio/audio-editor-view/src",
        "features/ui/kit/components/src",
        "features/ui/kit/dock/src",
        "features/ui/kit/window-parts/src",
    ] {
        sources(&root.join(folder), &mut files);
    }
    let (mut covers, mut silent) = (0, Vec::new());
    for at in files {
        let source = std::fs::read_to_string(&at).expect("read");
        let lines: Vec<String> = source.lines().map(|line| line.replace(' ', "")).collect();
        let draws = lines.iter().enumerate().any(|(n, line)| {
            let whole = line.contains("inset:0") || line.contains("width:100%;height:100%;z-index");
            let near = &lines[n.saturating_sub(3)..(n + 4).min(lines.len())];
            let shut = [".set(false)", ".set(None)", "close"];
            whole && line.contains("z-index") && near.iter().any(|line| shut.iter().any(|one| line.contains(one)))
        });
        if draws {
            covers += 1;
            let says = ["OnTop", "use_on_top", "dialogs::Escape", "keyboard_focus::Over"];
            if !says.iter().any(|one| source.contains(one)) {
                silent.push(at);
            }
        }
    }
    // The questions and windows made of `window_parts::Dialog` aren't among
    // them: that one says it for them all.
    assert!(covers > 5, "only {covers} found: they're drawn another way now");
    assert!(silent.is_empty(), "`components::OnTop` belongs in {silent:#?}");
}
