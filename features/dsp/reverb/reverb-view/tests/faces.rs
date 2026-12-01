//! The reverb declares its own faces in the shared form factors: its drawn
//! space as a 2U rack unit and as its panel; any other form factor is the
//! generic face, from the `reverb` contract's parameters.

#![cfg(feature = "reverb-ui")]

use dioxus::prelude::*;
use face::{FaceProps, ProcessorFace, Registry, Resolved};
use face_form::FormFactor;
use parameters::ParameterId;
use reverb_view::ui::forms::{FACES, PROCESSOR};

fn registry() -> Registry {
    Registry::new().with(&FACES)
}

#[test]
fn the_reverb_has_its_own_rack_and_panel_faces_and_the_generic_one_elsewhere() {
    assert_eq!(PROCESSOR, "fts:reverb", "the id a block names Signal's reverb by");
    assert_eq!(registry().forms(PROCESSOR), [FormFactor::Rack { units: 2 }, FormFactor::Panel]);
    assert!(matches!(registry().face(PROCESSOR, FormFactor::Rack { units: 2 }), Resolved::Own(_)));
    for form in [FormFactor::Block, FormFactor::Pedal, FormFactor::Lane, FormFactor::Mini] {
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
fn a_pedal_reverb_is_the_generic_face_of_its_contracts_parameters() {
    fn app() -> Element {
        rsx! { ProcessorFace { registry: registry(), processor: PROCESSOR.to_string(), face: face(FormFactor::Pedal) } }
    }
    let html = render(app);
    assert!(html.contains("face-generic") && html.contains("data-form=\"pedal\""), "{html}");
    assert!(html.contains("data-parameter=\"profile\"") && html.contains("Concert Hall"), "the space first: {html}");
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
