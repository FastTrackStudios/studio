//! The reverb declares its own faces in the shared form factors: its drawn
//! space as a 2U rack unit and as its panel; the kit's hardware, from the
//! `reverb` contract's parameters, as a pedal, a strip, a block and a head;
//! the generic face in the rest.

#![cfg(feature = "reverb-ui")]

use crate::ui::forms::{FACES, PROCESSOR};
use dioxus::prelude::*;
use face::{FaceProps, ProcessorFace, Registry, Resolved};
use face_form::FormFactor;
use parameters::ParameterId;

fn registry() -> Registry {
    Registry::new().with(&FACES)
}

#[test]
fn the_reverb_has_its_own_faces_and_the_generic_one_elsewhere() {
    assert_eq!(PROCESSOR, "fts:reverb", "the id a block names Signal's reverb by");
    let own = [
        FormFactor::Rack { units: 2 },
        FormFactor::Panel,
        FormFactor::Pedal,
        FormFactor::Lane,
        FormFactor::LaneTall,
        FormFactor::Block,
        FormFactor::AmpHead,
    ];
    assert_eq!(registry().forms(PROCESSOR), own);
    for form in own {
        assert!(matches!(registry().face(PROCESSOR, form), Resolved::Own(_)), "{form:?}");
    }
    for form in [FormFactor::Mini, FormFactor::Rack { units: 1 }, FormFactor::Series500 { slots: 1 }] {
        assert!(matches!(registry().face(PROCESSOR, form), Resolved::Generic), "{form:?}");
    }
}

fn render(app: fn() -> Element) -> String {
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

fn face(form: FormFactor) -> FaceProps {
    FaceProps {
        session: None,
        processor: String::new(),
        parameters: reverb::parameters(),
        values: Vec::new(),
        form,
        name: "Hall".into(),
        bypassed: false,
        on_change: EventHandler::new(|_: (ParameterId, f64)| {}),
        on_bypass: None,
    }
}

#[test]
fn a_pedal_reverb_is_hardware_from_its_contracts_parameters() {
    fn app() -> Element {
        rsx! { ProcessorFace { registry: registry(), processor: PROCESSOR.to_string(), face: face(FormFactor::Pedal) } }
    }
    let html = render(app);
    assert!(html.contains("face-hardware") && html.contains("data-form=\"pedal\""), "{html}");
    assert!(
        html.contains("data-knob=\"decay\"") && html.contains("data-footswitch"),
        "its knobs and its footswitch: {html}"
    );
    assert!(
        html.contains("data-switch=\"profile\"") && html.contains("Concert Hall"),
        "its space as a switch: {html}"
    );
}

#[test]
fn the_rack_face_is_the_drawn_space() {
    fn app() -> Element {
        rsx! { ProcessorFace { registry: registry(), processor: PROCESSOR.to_string(), face: face(FormFactor::Rack { units: 2 }) } }
    }
    let html = render(app);
    assert!(!html.contains("face-generic"), "{html}");
    assert!(!html.is_empty());
}
