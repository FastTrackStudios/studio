//! The browser follows the selection (Logic's Browser Focus): what an
//! inspector focuses is where it goes, unless its link is off.

use std::cell::RefCell;
use std::rc::Rc;

use crate::{BrowseFocus, Browser, Focus, Item, Kind, Libraries, Library, Place, Source};
use dioxus::prelude::*;

/// A rig: Drive, with a pedal slot holding two presets.
struct Rig;

impl Library for Rig {
    fn sources(&self) -> Vec<Source> {
        vec![Source {
            id: "rig".into(),
            name: "Guitar".into(),
            kind: Kind::Rig,
            group: 0,
        }]
    }

    fn items(&self, _: &str, path: &[String]) -> Vec<Item> {
        let item = |id: &str, kind, opens| Item {
            id: id.into(),
            name: id.into(),
            kind,
            opens,
            ..Item::default()
        };
        match path.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
            [] => vec![item("Drive", Kind::Module, true), item("Amp", Kind::Module, true)],
            ["Drive"] => vec![item("slot:Pedal", Kind::Slot, true)],
            ["Drive", "slot:Pedal"] => vec![item("Klon", Kind::Preset, false), item("Rat", Kind::Preset, false)],
            _ => Vec::new(),
        }
    }

    fn load(&self, _: &str, _: &[String], _: &Item) {}
}

type Slot = Rc<RefCell<Option<Signal<Option<Focus>>>>>;

/// What's focused as the window opens.
#[derive(Clone)]
struct Start(Option<Focus>);

#[component]
fn Window() -> Element {
    let start: Start = use_context();
    let focus = use_signal(|| start.0.clone());
    let slot: Slot = use_context();
    use_hook(|| *slot.borrow_mut() = Some(focus));
    use_context_provider(|| Libraries(Rc::new(Rig)));
    use_context_provider(|| BrowseFocus(focus));
    rsx! { Browser {} }
}

fn open(start: Option<Focus>) -> (VirtualDom, Signal<Option<Focus>>) {
    let slot: Slot = Rc::default();
    let mut dom = VirtualDom::new(Window)
        .with_root_context(slot.clone())
        .with_root_context(Start(start));
    dom.rebuild_in_place();
    let focus = slot.borrow().expect("the window made its focus");
    (dom, focus)
}

fn settle(dom: &mut VirtualDom) {
    for _ in 0..4 {
        dom.render_immediate(&mut dioxus::dioxus_vdom::NoOpMutations);
    }
}

fn pedal() -> Focus {
    Focus {
        place: Place::at("rig").inside("Drive").inside("slot:Pedal"),
        label: "Guitar · Drive · Pedal".into(),
    }
}

#[test]
fn a_focused_slot_takes_the_browser_to_its_presets() {
    let (mut dom, mut focus) = open(None);
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("Amp") && !html.contains("Klon"), "at the rig's top first");
    dom.in_runtime(|| focus.set(Some(pedal())));
    settle(&mut dom);
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("Klon") && html.contains("Rat"), "the pedal slot's presets: {html}");
    assert!(html.contains("Guitar · Drive · Pedal"), "said in its header");
}

#[test]
fn opened_with_a_slot_focused_it_opens_there() {
    let (dom, _) = open(Some(pedal()));
    let html = dioxus_ssr::render(&dom);
    assert!(
        html.contains("Klon") && !html.contains(">Amp<"),
        "the slot's presets, not the rig's top: {html}"
    );
    assert!(html.contains(r#"data-browser-link="true""#), "linked to begin with");
}
