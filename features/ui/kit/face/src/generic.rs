//! The face every processor has: its parameters as plain controls, as many
//! as the form factor has room for.

use dioxus::prelude::*;
use parameters::{Normalized, Parameter, ParameterId, Unit};

use crate::form::FormFactor;
use crate::registry::FaceProps;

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
/// then a control per parameter — a list for a choice, a switch for a
/// toggle, a slider along the taper for the rest — with its value as text.
#[allow(non_snake_case)]
pub fn GenericFace(props: FaceProps) -> Element {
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

#[component]
fn Control(parameter: Parameter, plain: f64, on_change: EventHandler<(ParameterId, f64)>) -> Element {
    let id = parameter.id.clone();
    let key = id_text(&id);
    let text = parameter.text(plain);
    let control = match &parameter.unit {
        Unit::Choice(names) => {
            let chosen = plain.round() as usize;
            let id = id.clone();
            rsx! {
                select {
                    class: "face-choice",
                    onchange: move |event: FormEvent| {
                        if let Ok(index) = event.value().parse::<usize>() {
                            on_change.call((id.clone(), index as f64));
                        }
                    },
                    for (index, name) in names.iter().enumerate() {
                        option { value: "{index}", selected: index == chosen, "{name}" }
                    }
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
        _ => {
            let position = parameter.normalize(plain).get();
            let step = parameter.step_count().filter(|steps| *steps > 1).map_or("any".to_string(), |steps| (1.0 / f64::from(steps - 1)).to_string());
            let along = parameter.clone();
            let id = id.clone();
            rsx! {
                input {
                    class: "face-slider",
                    r#type: "range",
                    min: "0",
                    max: "1",
                    step: "{step}",
                    value: "{position}",
                    oninput: move |event: FormEvent| {
                        if let Ok(position) = event.value().parse::<f64>() {
                            on_change.call((id.clone(), along.plain(Normalized::new(position))));
                        }
                    },
                }
            }
        }
    };
    rsx! {
        label { class: "face-control", "data-parameter": "{key}",
            span { class: "face-control-name", "{parameter.name}" }
            {control}
            span { class: "face-value", "{text}" }
        }
    }
}

