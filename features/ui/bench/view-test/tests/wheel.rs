//! The wheel as a real window sends it (winit's sign: up is positive, which
//! the harness sends as hardware does) reaches every handler in the DOM's
//! convention: turned up, a knob goes up and the arrangement scrolls up.

use std::sync::{Arc, Mutex};

use dioxus::prelude::*;
use fts_audio_ui::ParamHandle;
use fts_audio_ui::controls::Knob;
use fts_audio_ui::drag::DragProvider;
use headless_window::Headless;
use view_shell::View;
use view_test::Mounted;

/// A knob over a value held here, at half way.
fn knob_at_half() -> (Headless, Arc<Mutex<f32>>) {
    let value = Arc::new(Mutex::new(0.5f32));
    let handle = {
        let (read, write) = (value.clone(), value.clone());
        ParamHandle::new(
            move || *read.lock().expect("the value"),
            || {},
            move |next| *write.lock().expect("the value") = next,
            || {},
            String::new,
            || "Drive".to_owned(),
            |_| None,
        )
    };
    let vdom = VirtualDom::new_with_props(|handle: ParamHandle| rsx! { DragProvider { Knob { handle } } }, handle);
    (Headless::new(vdom, (200, 200), 0.0), value)
}

#[test]
fn a_wheel_turned_up_turns_a_knob_up() {
    let (mut window, value) = knob_at_half();
    let dial = window.middle("[data-testid=knob-Drive-dial]").expect("the knob's dial");
    window.wheel(dial, -1.0, 16.0);
    assert!(*value.lock().expect("the value") > 0.5, "up: {}", value.lock().expect("the value"));
    window.wheel(dial, 2.0, 32.0);
    assert!(*value.lock().expect("the value") < 0.5, "then down past where it was");
}

#[test]
fn a_wheel_turned_up_scrolls_the_arrangement_up() {
    let mut view = Mounted::new(View::Arrangement, view_fixtures::song());
    let at = view.at(2.0, view_fixtures::song::BASS);
    view.wheel(at, 3.0);
    let down = view.timeline().view.top;
    assert!(down > 0.0, "down first: {down}");
    view.wheel(at, -1.0);
    assert!(
        view.timeline().view.top < down,
        "then up: {} after {down}",
        view.timeline().view.top
    );
}
