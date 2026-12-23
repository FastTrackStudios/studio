//! The whole panel in a window with no screen: its header, its picker, the
//! face drawn as a widget, real pointer and key events.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use headless_window::Headless;

use super::small;
use crate::view::Change;
use crate::window::{EffectPanel, use_faces_provider};
use effect_face::Held;

/// The block a panel is on, and every change it asked for, in order.
#[derive(Clone, Default)]
struct Host {
    block: Rc<RefCell<(Held, Option<String>)>>,
    asked: Rc<RefCell<Vec<Change>>>,
}

#[component]
fn Root() -> Element {
    let host = use_context::<Host>();
    let library = use_context::<Rc<RefCell<Option<face_library::Library>>>>();
    use_faces_provider(|| library.borrow_mut().take().expect("the test's library"));
    let mut shown = use_signal(|| host.block.borrow().clone());
    let (held, face) = shown.read().clone();
    rsx! {
        div { style: "width:800px; height:520px;",
            EffectPanel {
                effect: "tone",
                held,
                face,
                on_change: move |changes: Vec<Change>| {
                    let mut block = host.block.borrow_mut();
                    for change in &changes {
                        let (held, face) = &mut *block;
                        change.apply(held, face);
                    }
                    host.asked.borrow_mut().extend(changes);
                    shown.set(block.clone());
                },
            }
        }
    }
}

struct Opened {
    window: Headless,
    host: Host,
    now: f64,
}

/// A panel on a `tone` block showing `face`, over the small library.
fn opened(name: &str, held: Held, face: Option<&str>) -> Opened {
    let host = Host::default();
    host.block.borrow_mut().0 = held;
    host.block.borrow_mut().1 = face.map(str::to_string);
    let (library, _) = small::library(name);
    let vdom = VirtualDom::new(Root)
        .with_root_context(host.clone())
        .with_root_context(Rc::new(RefCell::new(Some(library))));
    let mut window = Headless::new(vdom, (800, 520), 0.0);
    // Painted once: the face learns where it is.
    window.pixels();
    Opened { window, host, now: 0.0 }
}

impl Opened {
    fn press(&mut self, selector: &str) {
        let at = self.window.middle(selector).unwrap_or_else(|| panic!("no {selector}"));
        self.now += 1000.0;
        self.window.down(at, self.now);
        self.window.up(at, self.now);
        self.window.settle(self.now);
        self.window.pixels();
    }

    fn view(&self) -> String {
        for id in [small::BENCH, small::NIGHT, small::PEDAL] {
            if self.window.find(&format!("[data-face=\"{id}\"]")).is_some() {
                return id.into();
            }
        }
        panic!("no view shown")
    }

    fn face(&self) -> Option<String> {
        self.host.block.borrow().1.clone()
    }
}

#[test]
fn the_picker_switches_between_two_pros_and_a_face_and_keeps_the_values() {
    let mut opened = opened("picker", Held::from([("drive".into(), 7.0)]), None);
    assert_eq!(opened.view(), small::BENCH);
    let bench = opened.window.pixels();

    opened.press(&format!("[data-view=\"{}\"]", small::NIGHT));
    assert_eq!(opened.view(), small::NIGHT);
    assert_eq!(opened.face().as_deref(), Some(small::NIGHT));
    assert!(opened.window.pixels() != bench, "another picture");

    opened.press(&format!("[data-view=\"{}\"]", small::PEDAL));
    assert_eq!(opened.view(), small::PEDAL);
    opened.press("[data-view=\"pro\"]");
    assert_eq!(opened.view(), small::BENCH);
    assert_eq!(opened.face(), None);

    // The views alone changed.
    let asked = opened.host.asked.borrow().clone();
    assert_eq!(
        asked,
        [
            Change::Face(Some(small::NIGHT.into())),
            Change::Face(Some(small::PEDAL.into())),
            Change::Face(None)
        ]
    );
    assert_eq!(opened.host.block.borrow().0["drive"], 7.0);
}

#[test]
fn a_view_that_isnt_installed_is_said_and_kept() {
    let mut opened = opened("missing", Held::new(), Some("someone.tone.gone"));
    assert_eq!(opened.view(), small::BENCH);
    assert!(opened.window.find("[data-missing-view=\"someone.tone.gone\"]").is_some());
    assert_eq!(opened.face().as_deref(), Some("someone.tone.gone"));
    assert!(opened.host.asked.borrow().is_empty());
    // Picking one is the choice given up.
    opened.press("[data-view=\"pro\"]");
    assert_eq!(opened.face(), None);
    assert!(opened.window.find("[data-missing-view]").is_none());
}

#[test]
fn keys_go_to_the_plugins_keymap_and_what_it_leaves_to_the_face() {
    let mut opened = opened("keys", Held::new(), None);
    // The face is 400 × 240 in a box as wide as the window: find the hold
    // button by its place in the drawing.
    let (left, top, width, height) = opened.window.find("[data-package]").expect("the face");
    let fit = (width / 400.0).min(height / 240.0);
    let (x0, y0) = (left + (width - 400.0 * fit) / 2.0, top + (height - 240.0 * fit) / 2.0);
    let hold = (x0 + 230.0 * fit, y0 + 30.0 * fit);
    opened.window.down(hold, 1000.0);
    opened.window.up(hold, 1000.0);
    opened.window.settle(1000.0);
    opened.host.asked.borrow_mut().clear();

    // Space isn't in the keymap: the button's, held until it comes up.
    opened.window.key_down(" ", 1100.0);
    opened.window.settle(1100.0);
    let down = Change::Parameter {
        id: "hold".into(),
        value: 1.0,
    };
    let up = Change::Parameter {
        id: "hold".into(),
        value: 0.0,
    };
    assert_eq!(*opened.host.asked.borrow(), std::slice::from_ref(&down));
    opened.window.key_up(" ", 1200.0);
    opened.window.settle(1200.0);
    assert_eq!(*opened.host.asked.borrow(), [down, up]);

    // An arrow is: a step on the control last touched.
    let drive = (x0 + 100.0 * fit, y0 + 40.0 * fit);
    opened.window.down(drive, 2000.0);
    opened.window.up(drive, 2000.0);
    opened.window.settle(2000.0);
    opened.host.asked.borrow_mut().clear();
    opened.window.key("ArrowUp", 2100.0);
    opened.window.settle(2100.0);
    let asked = opened.host.asked.borrow().clone();
    let [Change::Parameter { id, value }] = asked.as_slice() else {
        panic!("{asked:?}")
    };
    assert_eq!(id, "drive");
    assert!((value - 2.2).abs() < 1e-6, "{value}");
}
