//! The whole window's frames while scrolling and zooming: the arrangement
//! over the mixer (the app's Session screenset) at 5120×1440 on 103 tracks
//! of 40 items, as old Studio's bench measured it (`daw-view-tools`'s
//! `bench`: scroll and zoom on each axis, 4.17 ms a frame for 240 fps). Each
//! phase is real wheel notches, one a frame; each frame is laid out and its
//! scene built, timed (`Headless::frame_cost`).
//!
//! The budget: 240 fps is 4.17 ms a frame, of which the GPU took about 1.5
//! on the owner's desktop (measured: the window's own split, `meter.rs`).
//! Laying out and building the scene must fit in the rest. Held in a
//! release build (`cargo test --release -p view-test --test frames`); a
//! debug build runs the phases and only reports.

use view_shell::View;
use view_test::{Modifiers, Mounted};

/// What laying out and building the scene may take, milliseconds.
const BUDGET_MS: f64 = 2.7;
/// Frames in each phase.
const FRAMES: usize = if cfg!(debug_assertions) { 3 } else { 60 };

#[test]
fn every_scroll_and_zoom_draws_within_the_240_fps_budget() {
    let mut view = Mounted::sized(View::Session, view_fixtures::stress(103, 40), (5120, 1440));
    let at = view.at(20.0, track::TrackId(4));
    let phases: [(&str, Modifiers, f64); 7] = [
        ("scroll down", Modifiers::empty(), 1.0),
        ("scroll up", Modifiers::empty(), -1.0),
        ("scroll across", Modifiers::SHIFT, 1.0),
        ("zoom in", Modifiers::CONTROL, -1.0),
        ("zoom out", Modifiers::CONTROL, 1.0),
        ("rows taller", Modifiers::ALT, -1.0),
        ("rows shorter", Modifiers::ALT, 1.0),
    ];
    // Warm: the first frames record what's on screen.
    for _ in 0..if cfg!(debug_assertions) { 2 } else { 10 } {
        view.wheel_frame(at, 0.0);
    }
    let mut over = Vec::new();
    for (name, held, lines) in phases {
        view.hold(held);
        let mut costs: Vec<_> = (0..FRAMES).map(|_| view.wheel_frame(at, lines)).collect();
        view.hold(Modifiers::empty());
        costs.sort_by_key(headless_window::FrameCost::cpu);
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
        let median = costs[FRAMES / 2];
        let (p99, max) = (costs[FRAMES * 99 / 100].cpu(), costs[FRAMES - 1].cpu());
        eprintln!(
            "{name:>13}: {:.2} ms (layout {:.2}, scene {:.2}, {} commands), 99% under {:.2}, longest {:.2}",
            ms(median.cpu()),
            ms(median.resolve),
            ms(median.scene),
            median.commands,
            ms(p99),
            ms(max)
        );
        if ms(median.cpu()) > BUDGET_MS {
            over.push(format!("{name}: {:.2} ms", ms(median.cpu())));
        }
    }
    if cfg!(not(debug_assertions)) {
        assert!(over.is_empty(), "over the {BUDGET_MS} ms budget: {over:?}");
    }
}
