//! The dock host's switches, in a window holding only the dock.

use std::{cell::RefCell, rc::Rc};

use crate::host::{inside, use_dock_provider, Catalog, Dock};
use dioxus::prelude::*;
use dock_model::dockspace::Rect;
use dock_model::screenset::{FormClass, Screensets};

/// The host's [`Dock`], once the window is built.
type Slot = Rc<RefCell<Option<Dock>>>;

#[component]
fn Window() -> Element {
    let slot: Slot = use_context();
    let sets = use_signal(|| Screensets::new(Vec::new()));
    let class = use_signal(|| FormClass::Desk);
    let dock = use_dock_provider(sets, class, Catalog::new(Vec::new()));
    use_hook(|| *slot.borrow_mut() = Some(dock));
    rsx! {}
}

fn open() -> (VirtualDom, Dock) {
    let slot: Slot = Rc::default();
    let mut dom = VirtualDom::new(Window).with_root_context(slot.clone());
    dom.rebuild_in_place();
    let dock = slot.borrow().expect("the window made its dock");
    (dom, dock)
}

#[test]
fn panels_can_be_arranged_unless_the_app_turns_it_off() {
    let (dom, dock) = open();
    dom.in_runtime(|| {
        dock.set_arranging(true);
        assert!(dock.arranging(), "holding the key arranges");
        dock.set_arrangeable(false);
        assert!(!dock.arranging(), "turned off, what was held lets go");
        dock.set_arranging(true);
        dock.toggle_arrange();
        assert!(!dock.arranging(), "neither the key nor the button arranges");
        assert!(!dock.arrangeable());
        dock.set_arrangeable(true);
        dock.set_arranging(true);
        assert!(dock.arranging(), "and on again, the key arranges");
    });
}

/// A window that opens past the edge has its buttons out of reach.
#[test]
fn a_floating_window_opens_inside_the_host() {
    let bay = Rect::new(160.0, 90.0, 1000.0, 640.0);
    assert_eq!(inside(bay, (1920.0, 1080.0)), bay, "there's room: where it lives");
    assert_eq!(
        inside(bay, (1100.0, 700.0)),
        Rect::new(100.0, 60.0, 1000.0, 640.0),
        "moved until all of it shows"
    );
    assert_eq!(
        inside(bay, (800.0, 600.0)),
        Rect::new(0.0, 0.0, 800.0, 600.0),
        "no bigger than the host"
    );
}
