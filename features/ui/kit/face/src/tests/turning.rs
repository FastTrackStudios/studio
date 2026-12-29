//! A knob under a quick hand: more than one notch between two pictures.

use crate::hardware::KnobControl;
use dioxus::dioxus_vdom::ElementId;
use dioxus::html::{PlatformEventData, SerializedHtmlEventConverter, SerializedWheelData, set_event_converter};
use dioxus::prelude::*;
use parameters::{Parameter, Unit};
use std::cell::Cell;
use std::{any::Any, rc::Rc};

fn drive() -> Parameter {
    Parameter::new("drive", "Drive", Unit::Decibels, -50.0, 50.0, 0.0)
}

/// A knob whose value is kept beside it, as a song keeps an effect's.
#[component]
fn Kept(value: Rc<Cell<f64>>) -> Element {
    let mut plain = use_signal(|| 0.0);
    let grab = use_signal(|| None);
    rsx! {
        KnobControl {
            parameter: drive(), plain: plain(), grab, label: "Drive", text: "", style: "", size: 40.0, accent: "#fff",
            on_change: move |(_, to): (_, f64)| {
                value.set(to);
                plain.set(to);
            },
            readout: rsx! {},
        }
    }
}

/// One notch of the wheel over the knob. It is sent to every element, and
/// only the one that listens takes it (it doesn't bubble).
fn notch(dom: &VirtualDom, up: bool) {
    for element in 1..32 {
        let wheel = SerializedWheelData {
            mouse: Default::default(),
            delta_mode: 1,
            delta_x: 0.0,
            delta_y: if up { -1.0 } else { 1.0 },
            delta_z: 0.0,
        };
        let event = Event::new(Rc::new(PlatformEventData::new(Box::new(wheel))) as Rc<dyn Any>, false);
        dom.runtime().handle_event("wheel", event, ElementId(element));
    }
}

#[test]
fn every_notch_counts_however_many_come_between_two_pictures() {
    set_event_converter(Box::new(SerializedHtmlEventConverter));
    let value = Rc::new(Cell::new(0.0));
    let mut dom = VirtualDom::new_with_props(Kept, KeptProps { value: value.clone() });
    dom.rebuild_in_place();
    let near = |to: f64| (value.get() - to).abs() < 1e-9;

    notch(&dom, true);
    assert!(near(1.0), "one notch is a hundredth of the way: {}", value.get());
    let _ = dom.render_immediate_to_vec();

    for _ in 0..5 {
        notch(&dom, true);
    }
    assert!(near(6.0), "five more before the next picture: {}", value.get());
    let _ = dom.render_immediate_to_vec();

    notch(&dom, false);
    notch(&dom, false);
    assert!(near(4.0), "and back, from where it is: {}", value.get());
}
