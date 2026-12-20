//! The face every processor has: its parameters as plain controls, as many
//! as the form factor has room for.

use dioxus::prelude::*;
use parameters::{Normalized, Parameter, ParameterId, Unit};

use crate::registry::FaceProps;
use face_form::FormFactor;

/// The controls a generic face shows in `form`: the automatable
/// parameters, in order, as many as it has room for, each with its plain
/// value (`values` in the same order; a missing one is its default).
pub fn generic_face(parameters: &[Parameter], values: &[f64], form: FormFactor) -> Vec<(Parameter, f64)> {
    let room = form.exposes().controls.unwrap_or(usize::MAX);
    parameters
        .iter()
        .enumerate()
        .filter(|(_, parameter)| parameter.automatable)
        .take(room)
        .map(|(n, parameter)| (parameter.clone(), values.get(n).copied().unwrap_or(parameter.default)))
        .collect()
}

fn id_text(id: &ParameterId) -> String {
    match id {
        ParameterId::Name(name) => name.clone(),
        ParameterId::Number(number) => number.to_string(),
    }
}

/// The generic face: name and on/off where the form factor shows them,
/// then a control per parameter — a button stepping through the choices
/// for a choice, a switch for a toggle, a slider along the taper for the
/// rest — with its value as text.
#[allow(non_snake_case)]
pub fn GenericFace(props: FaceProps) -> Element {
    count(|renders| &renders.faces);
    let exposes = props.form.exposes();
    let controls = generic_face(&props.parameters, &props.values, props.form);
    let on_change = props.on_change;
    let on_bypass = props.on_bypass;
    let bypassed = props.bypassed;
    let form = props.form;
    rsx! {
        div { class: "face face-generic", "data-form": form.id(),
            if exposes.name && !props.name.is_empty() {
                div { class: "face-name", "{props.name}" }
            }
            if exposes.bypass {
                button {
                    class: "face-bypass",
                    "aria-pressed": if bypassed { "false" } else { "true" },
                    onclick: move |_| if let Some(handler) = on_bypass { handler.call(!bypassed) },
                    if bypassed { "Off" } else { "On" }
                }
            }
            for (parameter, plain) in controls {
                Control { parameter, plain, on_change }
            }
        }
    }
}

/// How wide a generic slider's track is, in points.
pub const TRACK: f64 = 120.0;

/// Capture motion and release over the entire control surface, including
/// the space between knobs. Leaving ends the gesture unless it crosses
/// controls, as when routing a source to a different control.
#[component]
pub fn DragSurface(
    #[props(default)] cross_controls: bool,
    pressed: Option<EventHandler<MouseEvent>>,
    moved: EventHandler<MouseEvent>,
    released: EventHandler<()>,
    children: Element,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    rsx! {
        div {
            onmousedown: move |e| if let Some(start) = pressed { start.call(e); },
            onmousemove: move |e| moved.call(e),
            onmouseup: move |_| released.call(()),
            onmouseleave: move |_| if !cross_controls { released.call(()); },
            ..attributes,
            {children}
        }
    }
}

/// A slider along the parameter's taper: pressed, it jumps to where it was
/// pressed; dragged, it follows the pointer along its track.
#[component]
fn Slider(parameter: Parameter, plain: f64, on_change: EventHandler<(ParameterId, f64)>) -> Element {
    let mut grab = use_signal(|| None::<(f64, f64)>);
    let position = parameter.normalize(plain).get();
    let (pressed, moved) = (parameter.clone(), parameter.clone());
    let filled = position * TRACK;
    rsx! {
        DragSurface {
            class: "face-slider",
            "data-slider": "{id_text(&parameter.id)}",
            style: "position:relative; width:{TRACK}px; height:14px; background:#2a2a30; border-radius:7px; cursor:ew-resize;",
            moved: move |event: MouseEvent| {
                if let Some((x, at)) = grab() {
                    let to = (at + (event.client_coordinates().x - x) / TRACK).clamp(0.0, 1.0);
                    on_change.call((moved.id.clone(), moved.plain(Normalized::new(to))));
                }
            },
            released: move |_| grab.set(None),
            pressed: move |event: MouseEvent| {
                let at = (event.element_coordinates().x / TRACK).clamp(0.0, 1.0);
                grab.set(Some((event.client_coordinates().x, at)));
                on_change.call((pressed.id.clone(), pressed.plain(Normalized::new(at))));
            },
            div { style: "pointer-events:none; position:absolute; left:0; top:0; width:{filled}px; height:14px; background:#7aa2f7; border-radius:7px;" }
        }
    }
}

/// How often the faces and their controls rendered, counted by them (a
/// host that watches provides it as context). Not reactive: counting a
/// render must not cause one.
#[derive(Debug, Default)]
pub struct Renders {
    pub faces: std::cell::Cell<u32>,
    pub controls: std::cell::Cell<u32>,
}

impl Renders {
    pub fn all(&self) -> Vec<(&'static str, u32)> {
        vec![("face", self.faces.get()), ("control", self.controls.get())]
    }
}

pub(crate) fn count(which: impl Fn(&Renders) -> &std::cell::Cell<u32>) {
    if let Some(renders) = try_consume_context::<std::rc::Rc<Renders>>() {
        let cell = which(&renders);
        cell.set(cell.get() + 1);
    }
}

#[component]
fn Control(parameter: Parameter, plain: f64, on_change: EventHandler<(ParameterId, f64)>) -> Element {
    count(|renders| &renders.controls);
    let id = parameter.id.clone();
    let key = id_text(&id);
    let text = parameter.text(plain);
    let control = match &parameter.unit {
        // A button that steps to the next choice, its name on it. Not a
        // `select`: Blitz draws one's options run together as text, and
        // crashes laying out once one is taken out of the page.
        Unit::Choice(names) => {
            let count = names.len().max(1);
            let chosen = (plain.round().max(0.0) as usize).min(count - 1);
            let shown = names.get(chosen).cloned().unwrap_or_default();
            let id = id.clone();
            rsx! {
                button {
                    class: "face-choice",
                    "data-choice": "{key}",
                    onclick: move |_| on_change.call((id.clone(), ((chosen + 1) % count) as f64)),
                    "{shown}"
                }
            }
        }
        Unit::Toggle => {
            let on = plain >= 0.5;
            let id = id.clone();
            rsx! {
                button {
                    class: "face-toggle",
                    "aria-pressed": if on { "true" } else { "false" },
                    onclick: move |_| on_change.call((id.clone(), if on { 0.0 } else { 1.0 })),
                    if on { "On" } else { "Off" }
                }
            }
        }
        _ => rsx! { Slider { parameter: parameter.clone(), plain, on_change } },
    };
    rsx! {
        label { class: "face-control", "data-parameter": "{key}",
            span { class: "face-control-name", "{parameter.name}" }
            {control}
            span { class: "face-value", "{text}" }
        }
    }
}
