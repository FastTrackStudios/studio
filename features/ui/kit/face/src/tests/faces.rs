//! The form factors' sizes, the registry's choice, and the generic face
//! drawn for a parameter list no processor declared.

use crate::{FaceProps, GenericFace, ProcessorFace, ProcessorFaces, Registry, Resolved, generic_face};
use dioxus::prelude::*;
use face_form::{FormFactor, Size, SizeRule};
use parameters::{Parameter, ParameterId, Taper, Unit};

/// A made-up processor: a gain, a mode, a switch, a log frequency.
fn made_up() -> Vec<Parameter> {
    vec![
        Parameter::new("gain", "Gain", Unit::Decibels, -24.0, 24.0, 0.0),
        Parameter::choice("mode", "Mode", &["Clean", "Crunch", "Lead"]),
        Parameter::toggle("bright", "Bright", true),
        Parameter::new("freq", "Frequency", Unit::Hertz, 20.0, 20_000.0, 1_000.0).with_taper(Taper::Logarithmic),
    ]
}

fn props(form: FormFactor) -> FaceProps {
    FaceProps {
        session: None,
        processor: String::new(),
        parameters: made_up(),
        values: vec![-6.0, 2.0],
        form,
        name: "Made Up".into(),
        bypassed: false,
        on_change: EventHandler::new(|_: (ParameterId, f64)| {}),
        on_bypass: None,
    }
}

fn render(app: fn() -> Element) -> String {
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn the_generic_face_renders_every_parameter_of_a_made_up_list() {
    fn app() -> Element {
        rsx! { GenericFace { ..props(FormFactor::Panel) } }
    }
    let html = render(app);
    for id in ["gain", "mode", "bright", "freq"] {
        assert!(html.contains(&format!("data-parameter=\"{id}\"")), "{id} in {html}");
    }
    assert!(html.contains("data-form=\"panel\""));
    assert!(html.contains("Made Up") && html.contains("face-bypass"));
    assert!(html.contains("-6.0 dB"), "the gain's value as text: {html}");
    assert!(html.contains("Lead"), "the mode's choices: {html}");
    assert!(
        html.contains("1.00 kHz") || html.contains("1.0 kHz") || html.contains("1 kHz"),
        "the default frequency, as text: {html}"
    );
}

#[test]
fn a_small_form_shows_only_what_it_has_room_for() {
    let values = [-6.0, 2.0];
    assert_eq!(generic_face(&made_up(), &values, FormFactor::Block).len(), 2);
    assert_eq!(generic_face(&made_up(), &values, FormFactor::Panel).len(), 4);
    let shown = generic_face(&made_up(), &values, FormFactor::Panel);
    assert_eq!(
        (shown[0].1, shown[1].1, shown[2].1),
        (-6.0, 2.0, 1.0),
        "values given, then defaults"
    );
    fn mini() -> Element {
        rsx! { GenericFace { ..props(FormFactor::Mini) } }
    }
    let html = render(mini);
    assert!(
        !html.contains("face-bypass") && !html.contains("Made Up"),
        "a mini is the controls alone"
    );
}

#[allow(non_snake_case)]
fn OwnPedal(_: FaceProps) -> Element {
    rsx! { div { class: "own-pedal" } }
}

static DRIVE: ProcessorFaces = ProcessorFaces {
    processor: "fts:drive",
    faces: &[(FormFactor::Pedal, OwnPedal)],
    named: &[],
};

#[test]
fn a_registry_gives_a_processors_own_face_and_the_generic_one_otherwise() {
    let registry = Registry::new().with(&DRIVE);
    assert!(matches!(registry.face("fts:drive", FormFactor::Pedal), Resolved::Own(_)));
    assert!(matches!(
        registry.face("fts:drive", FormFactor::Rack { units: 2 }),
        Resolved::Generic
    ));
    assert!(matches!(registry.face("clap:com.x.verb", FormFactor::Pedal), Resolved::Generic));
    assert_eq!(registry.forms("fts:drive"), [FormFactor::Pedal]);
    assert!(registry.forms("clap:com.x.verb").is_empty());
}

#[test]
fn a_processor_face_draws_its_own_or_the_generic() {
    fn own() -> Element {
        let registry = Registry::new().with(&DRIVE);
        rsx! { ProcessorFace { registry, processor: "fts:drive".to_string(), face: props(FormFactor::Pedal) } }
    }
    fn hosted() -> Element {
        let registry = Registry::new().with(&DRIVE);
        rsx! { ProcessorFace { registry, processor: "vst3:ABCD".to_string(), face: props(FormFactor::Pedal) } }
    }
    assert!(render(own).contains("own-pedal"));
    let html = render(hosted);
    assert!(html.contains("face-generic") && html.contains("data-form=\"pedal\""));
}

#[test]
fn each_form_factor_has_its_size_rule() {
    let face = Size::new(960.0, 300.0);
    assert_eq!(
        FormFactor::Block.size(),
        SizeRule::Fixed {
            size: Size::new(184.0, 184.0),
            bleed: 16.0
        }
    );
    assert_eq!(FormFactor::Rack { units: 1 }.size_for(face), Size::new(960.0, 150.0));
    assert_eq!(FormFactor::Rack { units: 3 }.size_for(face), Size::new(960.0, 450.0));
    assert_eq!(FormFactor::Lane.size_for(face), Size::new(760.0, 164.0));
    assert_eq!(FormFactor::Panel.size_for(face), face);
    let two = FormFactor::Series500 { slots: 2 }.size_for(face);
    assert!((two.width - 2.0 * 38.0 * 7.4).abs() < 1e-9 && (two.height - 133.0 * 7.4).abs() < 1e-9);
    for form in FormFactor::ALL {
        assert_eq!(FormFactor::from_id(form.id()), Some(form), "{form:?}");
    }
    assert_eq!(FormFactor::from_id("panel"), Some(FormFactor::Panel));
}
