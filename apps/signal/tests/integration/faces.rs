//! A block's frame face, in Signal's own window: a block picked in the
//! routing grid opens as its face in the FX row, and a hand on the face
//! changes the block's parameter in the patch.
//!
//! The faces are generated into a folder of the test's own (`plugin-faces`),
//! the folder `SIGNAL_FRAME_DIR` names, as a developer's run would have it.
//! With `SIGNAL_SHOTS=<folder>` set the window is written there as it goes
//! (the pictures of the face editors).

#![allow(unsafe_code, reason = "the faces folder is named through the environment, as the app reads it")]

use super::common;

use std::path::Path;
use std::sync::Once;
use std::time::Duration;

use common::{Run, desktop, library};
use signal_pages::Mode;

const DESKTOP: (u32, u32) = (1600, 1000);

/// The faces the starter rig's gate, compressor, delay and reverb wear.
const FACES: &[&str] = &["51-gate", "56-comp", "60-dly-tape", "82-verb-plate"];

fn faces_folder() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let folder = std::env::temp_dir().join(format!("signal-faces-test-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("rig-faces")).expect("a faces folder");
        let only: Vec<String> = FACES.iter().map(|prefix| (*prefix).to_owned()).collect();
        let written = plugin_faces::write_only(&folder, &only);
        assert!(written >= FACES.len(), "plugin-faces wrote the faces: {written}");
        // SAFETY: before any thread of this test reads the environment.
        unsafe { std::env::set_var("SIGNAL_FRAME_DIR", &folder) };
    });
}

fn shot(run: &mut Run, name: &str) {
    let Some(folder) = std::env::var_os("SIGNAL_SHOTS") else { return };
    let now = run.now();
    run.window
        .settle_until_quiet(now, Duration::from_millis(300), Duration::from_secs(3));
    let picture = run.window.pixels();
    headless_window::write_png(&Path::new(&folder).join(name), &picture).expect("a picture");
}

/// The rig playing, in Signal's view, with the FX row up.
fn into_the_rig(root: &Path) -> Run {
    into_the_rig_at(root, DESKTOP)
}

/// The rig playing in a window `size` big.
fn into_the_rig_at(root: &Path, size: (u32, u32)) -> Run {
    faces_folder();
    let library = library(root);
    let (host, _) = desktop(root, &library, Mode::Standalone, None);
    let mut run = Run::with_faces(host, size);
    // Signal opens into the rig screen; a rig not yet playing is loaded
    // from the profile.
    run.until("the rig screen", Duration::from_secs(30), |run| {
        run.has("[data-signal-live=screen]") || run.has("[data-side-tab=Profile]")
    });
    if !run.has("[data-signal-live=screen]") {
        run.tap("[data-side-tab=Profile]");
        run.until("the profile", Duration::from_secs(30), |run| run.has("[data-signal-load-badge]"));
        run.tap("[data-signal-load-badge]");
    }
    run.until("the rig playing", Duration::from_secs(30), |run| {
        run.has("[data-signal-live=screen]")
    });
    // A rig with a chart opens on it: the routing grid is a tap away.
    run.tap("[data-foot=routing]");
    run.until("the routing grid", Duration::from_secs(30), |run| run.has("object[data-rev]"));
    run.tap("[data-foot=FX]");
    run.until("the FX row", Duration::from_secs(30), |run| run.has("[data-fx-block]"));
    run
}

/// Taps the routing grid, point by point, until the FX row is on block `id`.
/// An empty slot tapped on the way is filled: undone, and the grid back.
fn pick(run: &mut Run, id: &str) {
    let (x, y, w, h) = run
        .window
        .find("object[data-rev]")
        .or_else(|| run.window.find("[data-rev]"))
        .expect("the routing grid");
    let wanted = format!("[data-fx-block={id}]");
    // The grid knows where its blocks are once it has been painted.
    let _ = run.window.pixels();
    let mut at_y = y + 24.0;
    while at_y < y + h {
        let mut at_x = x + 24.0;
        while at_x < x + w {
            let now = run.now();
            run.window.move_to((at_x, at_y), false, now);
            run.window.down((at_x, at_y), now);
            run.window.up((at_x, at_y), now + 16.0);
            // The grid hands its pick to a task: a few frames for it.
            for _ in 0..4 {
                run.frame();
                if run.has(&wanted) {
                    return;
                }
            }
            let now = run.now();
            assert!(run.window.press("cmd+z", now));
            if !run.has("object[data-rev]") {
                run.tap("[data-foot=routing]");
                run.until("the grid again", Duration::from_secs(10), |run| run.has("object[data-rev]"));
                let _ = run.window.pixels();
            }
            at_x += 24.0;
        }
        at_y += 24.0;
    }
    panic!("no block {id} under the grid; on screen:\n{}", run.marks());
}

fn values(run: &Run) -> String {
    run.window
        .tree()
        .elements
        .iter()
        .find_map(|e| e.attr("data-fx-values").map(str::to_owned))
        .unwrap_or_default()
}

/// Drags across the face, a grid of starts, until the block's values change.
fn drag_until_it_changes(run: &mut Run) -> (String, String) {
    let (x, y, w, h) = run.window.find("[data-face]").expect("the face");
    let before = values(run);
    let mut at_y = y + 12.0;
    while at_y < y + h {
        let mut at_x = x + 12.0;
        while at_x < x + w {
            let now = run.now();
            run.window.move_to((at_x, at_y), false, now);
            run.window.down((at_x, at_y), now);
            run.window.move_to((at_x + 40.0, at_y - 30.0), true, now + 16.0);
            run.window.move_to((at_x + 80.0, at_y - 60.0), true, now + 32.0);
            run.window.up((at_x + 80.0, at_y - 60.0), now + 48.0);
            run.frame();
            run.frame();
            let after = values(run);
            if after != before {
                return (before, after);
            }
            at_x += 28.0;
        }
        at_y += 28.0;
    }
    panic!("nothing on the face changed the block; on screen:\n{}", run.marks());
}

#[test]
fn blocks_open_as_their_faces_and_a_hand_on_a_face_changes_the_patch() {
    let root = tempfile::tempdir().expect("a folder");
    let mut run = into_the_rig(root.path());
    shot(&mut run, "routing.png");

    run.step = "the delay";
    pick(&mut run, "delay");
    // Its panel (#1501): the Pro, on the tape machine the profile names.
    run.until("the delay's Pro", Duration::from_secs(20), |run| {
        run.has("[data-face=\"fts.delay.pro\"]") && run.has("[data-algorithm=tape]")
    });
    shot(&mut run, "delay-open.png");
    let (before, after) = drag_until_it_changes(&mut run);
    assert_ne!(before, after, "a control of the delay face moved a parameter of the block");
    shot(&mut run, "delay-edited.png");

    run.step = "the reverb";
    pick(&mut run, "verb");
    run.until("the reverb's Pro", Duration::from_secs(20), |run| {
        run.has("[data-face=\"fts.reverb.pro\"]")
    });
    shot(&mut run, "reverb-open.png");
    let (before, after) = drag_until_it_changes(&mut run);
    assert_ne!(before, after, "a control of the reverb face moved a parameter of the block");
    shot(&mut run, "reverb-edited.png");
}

/// The compressor in the FX row is its panel: the Pro, the full engine,
/// and its view switch; the LA-2A's face picked there selects the LA-2A.
/// At both iPads' sizes, landscape.
#[test]
fn the_compressor_opens_as_its_pro_and_switches_to_its_la2a_face_on_an_ipad() {
    for (size, name) in [((1194, 834), "ipad-11"), ((1366, 1024), "ipad-13")] {
        let root = tempfile::tempdir().expect("a folder");
        let mut run = into_the_rig_at(root.path(), size);
        run.step = "the compressor";
        pick(&mut run, "comp");
        run.until("the compressor's Pro", Duration::from_secs(20), |run| {
            run.has("[data-face=\"fts.comp.pro\"]")
        });
        shot(&mut run, &format!("{name}-comp-pro.png"));
        // Too small in the row: over the whole window, then back.
        run.tap("[data-panel-expand=false]");
        run.until("the Pro over the window", Duration::from_secs(10), |run| {
            run.has("[data-expanded=true]")
        });
        shot(&mut run, &format!("{name}-comp-pro-expanded.png"));
        run.tap("[data-panel-expand=true]");
        run.until("the Pro in its row", Duration::from_secs(10), |run| {
            run.has("[data-expanded=false]")
        });
        run.tap("[data-view=\"fts.comp.la2a-gray\"]");
        run.until("the LA-2A's face", Duration::from_secs(20), |run| {
            run.has("[data-face=\"fts.comp.la2a-gray\"]")
        });
        let algorithm = run
            .window
            .tree()
            .elements
            .iter()
            .find_map(|e| e.attr("data-algorithm").map(str::to_owned));
        assert_eq!(algorithm.as_deref(), Some("la2a"), "the LA-2A selected with its face");
        shot(&mut run, &format!("{name}-comp-la2a.png"));
    }
}
