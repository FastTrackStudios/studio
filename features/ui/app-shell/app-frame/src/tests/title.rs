//! What sits in the title strip keeps its presses; the strip's empty part
//! moves the window, and a double press there zooms it, once.

use std::cell::RefCell;

use app_shell::ui::WindowControls;
use dioxus::prelude::*;
use headless_window::Headless;

use crate::tabs::{NewTab, TabFace};
use crate::title::{TitleDrag, TitleSpace, is_own};

thread_local! {
    static ASKED: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

fn asked(what: &'static str) {
    ASKED.with_borrow_mut(|asked| asked.push(what));
}

fn strip() -> Element {
    use_context_provider(|| WindowControls {
        minimize: None,
        toggle_maximize: Some(Callback::new(|()| asked("zoom"))),
        close: None,
        drag: Some(Callback::new(|()| asked("move"))),
        focused: None,
        system_lights: None,
    });
    rsx! {
        div { style: "width:800px; height:32px;",
            TitleDrag { style: "position:relative; width:100%; height:100%; display:flex; align-items:center; gap:2px;",
                TabFace { title: "One", colour: None, open: false, onpress: |()| asked("tab"), onclose: |()| asked("close") }
                NewTab { title: "New", onpress: |_| asked("new") }
                TitleSpace { div { "data-room": "", style: "width:100px; height:20px;" } }
                div { "data-icon": "", style: "width:44px; height:20px;",
                    onpointerdown: move |event| event.stop_propagation(),
                    onclick: |_| asked("icon"),
                }
            }
        }
    }
}

/// What two quick presses on `selector` ask for.
fn pressed_twice(selector: &str) -> Vec<&'static str> {
    ASKED.with_borrow_mut(Vec::clear);
    let mut window = Headless::new(VirtualDom::new(strip), (800, 100), 0.0);
    let at = window.middle(selector).expect("it is in the strip");
    for _ in 0..2 {
        window.down(at, 1000.0);
        window.up(at, 1000.0);
    }
    ASKED.with_borrow(Clone::clone)
}

#[test]
fn two_quick_presses_on_something_in_the_strip_are_its_own() {
    assert_eq!(pressed_twice("[data-tab-new]"), ["new", "new"]);
    assert_eq!(pressed_twice("[data-tab]"), ["tab", "tab"]);
    assert_eq!(pressed_twice("[data-tab-close]"), ["close", "close"]);
    assert_eq!(pressed_twice("[data-icon]"), ["icon", "icon"]);
}

#[test]
fn a_double_press_on_the_empty_part_zooms_the_window_once() {
    assert_eq!(pressed_twice("[data-room]"), ["move", "move", "zoom"]);
}

#[test]
fn a_double_press_is_the_strips_only_where_its_last_press_was() {
    assert!(is_own(Some((100.0, 10.0)), (102.0, 9.0)));
    assert!(!is_own(Some((100.0, 10.0)), (110.0, 10.0)));
    assert!(!is_own(None, (100.0, 10.0)));
}
