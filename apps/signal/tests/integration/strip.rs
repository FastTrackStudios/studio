//! The rig's whole screen, a rig playing: what the song strip and the set's
//! side answer, and the window's keys once something that held them is gone.

use super::common::{Gate, Run, desktop_with, library};
use signal_pages::{HostRef, Mode, RigNow};
use std::time::Duration;

const SOON: Duration = Duration::from_secs(20);

fn opened(root: &std::path::Path) -> (HostRef, Run) {
    let library = library(root);
    let (host, _) = desktop_with(root, &library, Mode::Standalone, None, true, Gate::default());
    let mut run = Run::open(host.clone(), (1440, 900));
    run.step = "opened";
    run.until("the rig", SOON, |_| matches!(host.0.rig(), RigNow::Playing { .. }));
    run.until("the rig's screen", SOON, |run| {
        !run.has("[data-signal-loading]") && run.has("[data-signal-stack=Clean]")
    });
    (host, run)
}

fn press(run: &mut Run, key: &str) {
    let now = run.now();
    run.window.press(key, now);
}

/// The view a key asks for comes: alt+4 is the routing, alt+6 the
/// arrangement.
fn keys_answer(run: &mut Run, after: &'static str) {
    run.step = after;
    for (key, middle) in [
        ("alt+6", "[data-signal-middle=arrangement]"),
        ("alt+4", "[data-signal-middle=routing]"),
    ] {
        // The focus comes back a frame after what had it goes.
        run.frame();
        run.frame();
        press(run, key);
        run.until(middle, Duration::from_secs(3), |run| run.has(middle));
    }
}

#[test]
fn the_windows_keys_answer_after_what_had_them_is_gone() {
    let root = tempfile::tempdir().expect("a folder");
    let (_host, mut run) = opened(root.path());
    keys_answer(&mut run, "from the start");
    press(&mut run, "alt+3");
    run.until("the chart", SOON, |run| run.has("[data-engraved-page]"));
    keys_answer(&mut run, "after the chart");
    press(&mut run, "alt+5");
    run.until("the browser", SOON, |run| run.has("[data-browser-search]"));
    run.tap("[data-browser-search]");
    run.until("its field", Duration::from_secs(3), |run| !run.has("[data-browser-search]"));
    run.tap("[data-foot=Routing]");
    keys_answer(&mut run, "after the browser's search");
    press(&mut run, "alt+6");
    run.until("the arrangement", SOON, |run| run.has("[data-arrangement-press=play]"));
    run.tap("[data-arrangement-press=play]");
    run.frame();
    press(&mut run, "alt+4");
    keys_answer(&mut run, "after the arrangement's bar");
    let more = "[data-more=Clean\u{a0}actions]";
    run.tap(more);
    run.until("its menu", Duration::from_secs(3), |run| run.has("[data-menu-item=p1]"));
    run.tap("[data-menu-item=p1]");
    run.until("the menu gone", Duration::from_secs(3), |run| !run.has("[data-menu-item=p1]"));
    keys_answer(&mut run, "after a menu");
}

#[test]
fn the_strips_steps_and_bar_say_where_they_go() {
    let root = tempfile::tempdir().expect("a folder");
    let (_host, mut run) = opened(root.path());
    assert!(
        run.has("[data-signal-strip-step=back][data-goes=false]"),
        "no song before the first"
    );
    assert!(run.has("[data-signal-strip-section=back][data-goes=false]"), "nor a section");
    assert!(!run.has("[data-signal-strip-step=on][data-goes=false]"), "the next song is there");

    // The song has no sections: a tap on the bar puts the playhead there.
    run.step = "a tap on the bar";
    let at_start = run.values("data-signal-playhead");
    run.tap("[data-progress-section=2]");
    run.until("the playhead there", Duration::from_secs(3), |run| {
        run.values("data-signal-playhead") != at_start
    });

    run.step = "the last song";
    run.tap("[data-signal-strip-step=on]");
    run.until("song two", Duration::from_secs(5), |run| {
        !run.has("[data-signal-strip-step=back][data-goes=false]")
    });
    run.tap("[data-signal-strip-step=on]");
    run.until("the last", Duration::from_secs(5), |run| {
        run.has("[data-signal-strip-step=on][data-goes=false]")
    });
}

#[test]
fn a_tap_on_the_stack_playing_steps_it() {
    let root = tempfile::tempdir().expect("a folder");
    let (host, mut run) = opened(root.path());
    let playing = || host.0.live().rig.playing();
    let mut heard = vec![playing()];
    for _ in 0..3 {
        let was = playing();
        run.tap("[data-signal-stack=Clean]");
        run.until("the next patch", Duration::from_secs(3), |_| playing() != was);
        heard.push(playing());
    }
    assert_eq!(heard[0], heard[3], "three patches, and round again: {heard:?}");
    assert!(heard[0] != heard[1] && heard[1] != heard[2] && heard[2] != heard[0], "{heard:?}");
}

#[test]
fn alt_and_a_double_click_types_a_macros_value() {
    let root = tempfile::tempdir().expect("a folder");
    let (_host, mut run) = opened(root.path());
    let gate = |run: &Run| {
        run.values("data-macro-value")
            .first()
            .map(|(value, _)| value.clone())
            .expect("the macros")
    };
    assert_ne!(gate(&run), "30%");
    let at = run.window.middle("[data-macro-value]").expect("the first macro");
    run.window.hold(dioxus::prelude::Modifiers::ALT);
    for _ in 0..2 {
        let now = run.now();
        run.window.down(at, now);
        run.window.up(at, now + 8.0);
        run.frame();
    }
    run.window.hold(dioxus::prelude::Modifiers::empty());
    run.frame();
    for key in ["3", "0", "Enter"] {
        let now = run.now();
        run.window.key(key, now);
        run.frame();
    }
    run.until("30%", Duration::from_secs(3), |run| gate(run) == "30%");
}
