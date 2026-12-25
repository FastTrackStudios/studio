//! Signal at each size it's played at: an iPad on its side and upright, a
//! phone upright and on its side. Every button of the bars is on screen and
//! big enough for a finger.

use super::common::{Gate, Run, desktop_with, library};
use signal_pages::{Mode, RigNow};
use std::time::Duration;

const SIZES: [(&str, (u32, u32)); 4] = [
    ("ipad", (1180, 820)),
    ("ipad-upright", (820, 1180)),
    ("phone", (390, 844)),
    ("phone-side", (844, 390)),
];
/// Apple's least target, points.
const FINGER: f32 = 44.0;

/// The buttons marked `mark` that a finger can't press: off the window's
/// edge, or too small.
fn missed(run: &Run, mark: &str) -> Vec<String> {
    let tree = run.window.tree();
    tree.elements
        .iter()
        .filter_map(|element| {
            let name = element.attr(mark).filter(|_| element.tag == "button")?;
            let (x, y, w, h) = element.shown;
            (w < FINGER || h < FINGER).then(|| format!("{name}: {w:.0}x{h:.0} of it shown at {x:.0},{y:.0}"))
        })
        .collect()
}

/// What's drawn as a box: a character the window's font hasn't.
fn boxes(run: &Run) -> Vec<String> {
    let missing = run.window.missing_glyphs();
    missing
        .into_iter()
        .map(|(text, glyph)| format!("no {glyph:?} for {text:?}"))
        .collect()
}

#[test]
fn the_bars_and_the_stage_fit_a_finger_at_every_size() {
    let mut wrong = Vec::new();
    for (name, size) in SIZES {
        let root = tempfile::tempdir().expect("a folder");
        let library = library(root.path());
        let (host, _) = desktop_with(root.path(), &library, Mode::Standalone, None, true, Gate::default());
        let mut run = Run::open(host.clone(), size);
        run.step = name;
        run.until("the rig", Duration::from_secs(20), |_| {
            matches!(host.0.rig(), RigNow::Playing { .. })
        });
        run.until("no loading screen", Duration::from_secs(20), |run| {
            !run.has("[data-signal-loading]")
        });
        picture(&mut run, name);
        wrong.extend(missed(&run, "data-foot").into_iter().map(|each| format!("{name}: foot {each}")));
        for view in ["alt+2", "alt+3", "alt+4", "alt+5", "alt+6"] {
            let now = run.now();
            run.window.press(view, now);
            run.frame();
            wrong.extend(boxes(&run).into_iter().map(|each| format!("{name}, {view}: {each}")));
        }
        // A phone upright has it as a page of its own.
        if name == "phone" {
            run.tap("[data-home-tab=Switches]");
        } else {
            let now = run.now();
            run.window.press("alt+7", now);
        }
        run.frame();
        wrong.extend(boxes(&run).into_iter().map(|each| format!("{name}: {each}")));
        if run.has("[data-signal-stage]") {
            picture(&mut run, &format!("{name}-stage"));
            wrong.extend(missed(&run, "data-stage").into_iter().map(|each| format!("{name}: stage {each}")));
        } else {
            wrong.push(format!("{name}: no stage"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The picture of what's on screen, where `SIGNAL_SHOTS` names a folder.
fn picture(run: &mut Run, name: &str) {
    let Some(folder) = std::env::var_os("SIGNAL_SHOTS") else { return };
    let now = run.now();
    run.window
        .settle_until_quiet(now, Duration::from_millis(300), Duration::from_secs(3));
    let picture = run.window.pixels();
    headless_window::write_png(&std::path::Path::new(&folder).join(format!("size-{name}.png")), &picture).expect("a picture");
}
