//! Settings › Audio's seek pre-roll, drawn headless: the project's setting
//! shown (on for playback, 150 ms), and each switch and wait pressed sends
//! the project's own change for it.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use dioxus::prelude::*;

use crate::settings::{Section, Settings, View};
use crate::status_icons::{AudioChange, Reading};

/// What the page asked for, in order.
#[derive(Clone)]
struct Asked(Rc<RefCell<Vec<AudioChange>>>);

#[component]
fn Page() -> Element {
    let asked = use_context::<Asked>();
    let read = use_callback(|()| Reading {
        device: "null".into(),
        rate: Some(48_000),
        block: Some(256),
        ..Reading::default()
    });
    let view = View {
        engine: None,
        command: Default::default(),
        zooming: timeline_view_model::tools::ZoomingCell::default(),
        pointer_line: Rc::new(Cell::new(false)),
        meter_hz: Rc::new(Cell::new(30)),
    };
    rsx! {
        div { style: "position:absolute; inset:0; display:flex; background:#111214;",
            Settings { read, on_audio: move |change| asked.0.borrow_mut().push(change), section: Section::Audio, view }
        }
    }
}

fn press(window: &mut headless_window::Headless, selector: &str, at_ms: f64) {
    let at = window.middle(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
    window.down(at, at_ms);
    window.up(at, at_ms + 30.0);
    window.settle(at_ms + 60.0);
}

#[test]
fn the_seek_preroll_is_shown_and_its_switches_and_wait_send_the_projects_changes() {
    let asked = Asked(Rc::default());
    let vdom = VirtualDom::new(Page).with_root_context(asked.clone());
    let mut window = headless_window::Headless::new(vdom, (900, 1300), 0.0);
    window.settle(16.0);
    let _ = window.pixels();
    assert!(
        window.find("[data-settings-toggle=seek-preroll][data-settings-on=true]").is_some(),
        "on for playback"
    );
    assert!(
        window
            .find("[data-settings-toggle=seek-preroll-live][data-settings-on=false]")
            .is_some(),
        "off with live input"
    );
    assert!(
        window
            .find("[data-settings-pick=seek-preroll-ms-150][data-settings-on=true]")
            .is_some(),
        "150 ms, Signal's lead"
    );
    let out = std::path::Path::new(crate::tests::target_tmpdir()).join("settings");
    std::fs::create_dir_all(&out).expect("a folder for the picture");
    headless_window::write_png(&out.join("seek-preroll.png"), &window.pixels()).expect("pictured");
    press(&mut window, "[data-settings-toggle=seek-preroll]", 100.0);
    press(&mut window, "[data-settings-toggle=seek-preroll-live]", 200.0);
    press(&mut window, "[data-settings-pick=seek-preroll-ms-300]", 300.0);
    assert_eq!(
        *asked.0.borrow(),
        [
            AudioChange::SeekPrerollPlayback(false),
            AudioChange::SeekPrerollLiveInput(true),
            AudioChange::SeekPrerollLength(300)
        ]
    );
}

#[test]
fn a_focused_settings_switch_accepts_enter_and_space() {
    let asked = Asked(Rc::default());
    let vdom = VirtualDom::new(Page).with_root_context(asked.clone());
    let mut window = headless_window::Headless::new(vdom, (900, 1300), 0.0);
    window.settle(16.0);
    press(&mut window, "[data-settings-toggle=seek-preroll]", 100.0);
    asked.0.borrow_mut().clear();
    window.key("Enter", 200.0);
    window.settle(260.0);
    window.key(" ", 300.0);
    window.settle(360.0);
    // Page supplies a fixed reading, so each press asks for off.
    assert_eq!(
        *asked.0.borrow(),
        [AudioChange::SeekPrerollPlayback(false), AudioChange::SeekPrerollPlayback(false)]
    );
}
