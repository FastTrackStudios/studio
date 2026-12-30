//! The arrangement with the window's bar (`Host::with_window_bar`), as a
//! page in a browser shows it: the zoom's sliders in place of its own
//! buttons, and New track under the last one.

use crate::Mounted;
use view_shell::{Host, View};

const SIZE: (u32, u32) = (1280, 1400);

#[test]
fn the_zoom_is_sliders_and_new_track_adds_one() {
    let plain = Mounted::sized(View::Arrangement, view_fixtures::song(), SIZE);
    assert!(plain.find("data-template-browser", "").is_some() && plain.find("data-zoom-sliders", "").is_none());

    let mut barred = Mounted::hosted_by(View::Arrangement, view_fixtures::song(), SIZE, Host::with_window_bar);
    assert!(barred.find("data-template-browser", "").is_none() && barred.find("data-zoom-sliders", "").is_some());

    let before = barred.project().tracks.len();
    let plus = barred.middle("data-toolbar-widget", "NewTrackBelow").expect("under the last track");
    barred.click(plus);
    assert_eq!(barred.project().tracks.len(), before + 1);
}

#[test]
fn the_grid_menu_selects_a_frame_step() {
    let mut fixture = view_fixtures::automation();
    fixture.timeline.view.grid = timeline::Grid::Bar;
    let mut view = Mounted::hosted_by(View::Arrangement, fixture, (1280, 720), Host::with_window_bar);
    let button = view.middle("data-grid", "Bar").expect("grid chip");
    view.click(button);
    view.settle();
    assert!(view.find("data-menu-check", "Bar").is_some());
    assert!(view.find("data-menu-check", "Smart").is_none());
    assert!(!view.window.missing_glyphs().iter().any(|(_, c)| *c == '\u{2713}'));
    let rates = view.middle("data-menu-submenu", "Frames and samples").expect("rates");
    view.click(rates);
    view.settle();
    if let Some(path) = std::env::var_os("GRID_PICTURE") {
        let (width, height, rgba) = view.pixels();
        headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
    }
    let row = view.middle("data-menu-item", "1 frame · 25 fps").expect("frame row");
    view.click(row);
    view.settle();
    assert_eq!(view.timeline().view.grid, timeline::Grid::Frames { fps: 25 });
}

#[test]
fn toggling_a_snap_target_keeps_the_grid_and_other_targets() {
    let mut fixture = view_fixtures::automation();
    fixture.timeline.view.grid = timeline::Grid::Bar;
    let mut view = Mounted::hosted_by(View::Arrangement, fixture, (1080, 520), Host::with_window_bar);
    for (name, label) in [
        ("data-grid", "Bar"),
        ("data-menu-submenu", "Snap to"),
        ("data-menu-item", "Razor edges"),
    ] {
        let at = view.middle(name, label).unwrap_or_else(|| panic!("missing {label}"));
        view.click(at);
        view.settle();
    }
    let settings = view.timeline().view;
    assert_eq!(settings.grid, timeline::Grid::Bar);
    assert_eq!(
        settings.targets,
        timeline::SnapTargets {
            razor: true,
            ..Default::default()
        }
    );
}

#[test]
fn continuous_follow_keeps_the_playhead_centred() {
    let mut fixture = view_fixtures::song();
    fixture.timeline.view.zoom = 100.0;
    let mut view = Mounted::hosted_by(View::Arrangement, fixture, (1280, 720), Host::with_window_bar);
    let button = view.middle("data-follow-mode", "Follow").expect("follow");
    view.click(button);
    view.settle();
    if let Some(path) = std::env::var_os("FOLLOW_PICTURE") {
        let (width, height, rgba) = view.pixels();
        headless_window::write_png(std::path::Path::new(&path), &headless_window::Picture { width, height, rgba }).unwrap();
    }
    let row = view.middle("data-menu-item", "Continuous follow").expect("continuous");
    assert!(
        (row.0 - button.0).abs() < 90.0 && row.1 > button.1,
        "the menu opens below its button"
    );
    view.click(row);
    view.settle();
    assert!(view.timeline().view.follow && view.timeline().view.continuous);
    view.run(timeline_view_model::Edit::Transport(transport::TransportAction::Play))
        .unwrap();
    view.tick(8000.0);
    view.settle();
    let first = view.timeline().view.scroll;
    assert!(first > 0.0);
    view.tick(500.0);
    view.settle();
    assert!((view.timeline().view.scroll - first - 0.5).abs() < 0.02);
    view.hold(crate::Modifiers::SHIFT)
        .wheel((710., 400.), 16.)
        .hold(crate::Modifiers::empty());
    view.settle();
    let manual = view.timeline().view.scroll;
    assert!(manual > view.playhead(), "manual page {manual}, head {}", view.playhead());
    view.tick(250.);
    assert_eq!(view.timeline().view.scroll, manual);
    assert!(view.find("data-follow-mode", "Paused").is_some());
    view.tick((manual - view.playhead() + 0.2) * 1000.);
    assert!(view.find("data-follow-mode", "Smooth").is_some());
    assert!((view.playhead() - view.timeline().view.scroll - (8. - first)).abs() < 0.02);
}
