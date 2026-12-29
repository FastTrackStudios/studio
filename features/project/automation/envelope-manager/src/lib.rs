//! The envelope manager (#1120): every parameter a song can automate, under
//! its track: the strip's, its sends', its effects'. What's automated is
//! listed first of all; "Everything" lists the rest too. Typed words find a
//! line by its track, effect and parameter together (`gtr eq gain`).
//!
//! A line's switches show its lane, arm it, bypass it or clear its points;
//! the same switch in the heading does it to everything listed, as one
//! step. A name pressed goes to its lane. Every gesture is one `execute` of
//! named actions, worked out first as plain values ([`model`]).
//!
//! Only the lines in sight are drawn, so a song of 200 tracks lists as fast
//! as a small one.

mod model;
#[cfg(test)]
mod tests;

pub use model::{Asked, Control, Heading, Line, Switch, gone_to, lines, switched};

use std::rc::Rc;

use actions::Action;
use dioxus::prelude::*;
use effect_chains::BlockId;
use mixer_view_model::modes;
use parameters::Parameter;
use project::ProjectState;

const STYLE: &str = include_str!("envelope_manager.css");

/// A line's height and the head's, as the style sheet has them.
const LINE: f64 = 26.0;
const HEAD: f64 = 34.0 + 24.0;
/// How far a wheel's line scrolls.
const WHEEL_PX: f64 = 48.0;
/// Lines drawn past the ones in sight, so a scroll never shows a gap.
const SPARE: usize = 4;

/// The parameters of an effect, asked of the engine: none for a plug-in
/// whose list isn't known here.
pub type Parameters = Callback<BlockId, Option<Rc<Vec<Parameter>>>>;

/// The list, over `project`; every gesture sends its actions to `execute`,
/// one call each.
#[component]
pub fn EnvelopeManager(project: ProjectState, parameters: Parameters, execute: EventHandler<Vec<Action>>) -> Element {
    let mut asked = use_signal(Asked::default);
    let mut at = use_signal(|| 0.0_f64);
    let mut room = use_signal(|| 520.0_f64);
    let mut panel = use_signal(|| None::<Rc<MountedData>>);
    let mut sliding = use_signal(|| None::<(f64, f64)>);
    let all = use_memo(use_reactive!(|project| Rc::new(lines(&project, &asked.read(), &|block| {
        parameters.call(block)
    }))));
    // What each line's gestures are worked out against: shared, not copied for each.
    let project = Rc::new(project);
    let listed = all();
    let end = (listed.len() as f64 * LINE - room()).max(0.0);
    let top = at().clamp(0.0, end);
    let first = (top / LINE) as usize;
    let last = (first + (room() / LINE) as usize + 1 + SPARE).min(listed.len());
    let controls = listed.iter().filter_map(|line| match line {
        Line::Control(control) => Some(control),
        Line::Track(_) => None,
    });
    let count = controls.clone().count();
    let count = format!("{count} {}", if count == 1 { "parameter" } else { "parameters" });
    // The bar's length and place, when there's more than fits.
    let thumb = (end > 0.0).then(|| {
        let length = (room() * room() / (listed.len() as f64 * LINE)).max(24.0);
        (top / end * (room() - length), length)
    });

    let measure = move || {
        spawn(async move {
            let Some(mounted) = panel.peek().clone() else { return };
            if let Ok(rect) = mounted.get_client_rect().await
                && rect.size.height > HEAD
                && *room.peek() != rect.size.height - HEAD
            {
                room.set(rect.size.height - HEAD);
            }
        });
    };
    let heads = Switch::ALL.map(|which| {
        let of: Vec<&Control> = controls
            .clone()
            .filter(|control| control.envelope.is_some() && which.can(control))
            .collect();
        (which, !of.is_empty() && of.iter().all(|control| which.of(control)), of.len())
    });

    rsx! {
        style { {STYLE} }
        div {
            class: "fts-em",
            "data-envelope-manager": "",
            onmounted: move |event| {
                panel.set(Some(event.data()));
                measure();
            },
            onresize: move |_| measure(),
            onmousemove: move |event| {
                if let (Some((from, was)), Some((_, length))) = (sliding(), thumb) {
                    let by = event.client_coordinates().y - from;
                    at.set((was + by / (room() - length).max(1.0) * end).clamp(0.0, end));
                }
            },
            onmouseup: move |_| sliding.set(None),
            onmouseleave: move |_| sliding.set(None),
            div { class: "fts-em-head",
                span { class: "fts-em-title", "Automation" }
                input {
                    class: "fts-em-filter",
                    "data-envelope-filter": "",
                    placeholder: "Find track, effect or parameter",
                    value: "{asked.read().words}",
                    oninput: move |event| {
                        asked.write().words = event.value();
                        at.set(0.0);
                    },
                    // Typed here, never the window's keys.
                    onkeydown: move |event: KeyboardEvent| {
                        event.stop_propagation();
                        if event.key() == Key::Named(NamedKey::Escape) {
                            asked.write().words.clear();
                        }
                    },
                }
                for (all, label, title) in [(false, "With points", "Only what's automated"), (true, "Everything", "Everything that can be automated")] {
                    button {
                        class: if asked.read().all == all { "fts-em-which on" } else { "fts-em-which" },
                        "data-envelope-all": "{all}",
                        title,
                        onclick: move |_| {
                            asked.set(Asked { words: asked.peek().words.clone(), all, turned: Default::default() });
                            at.set(0.0);
                        },
                        "{label}"
                    }
                }
                span { class: "fts-em-count", "{count}" }
            }
            div { class: "fts-em-columns",
                span { class: "c-name", "Name" }
                span { class: "c-points", "Points" }
                for (which, on, many) in heads {
                    span { class: "c-switch",
                        button {
                            class: if on && which != Switch::Clear { "every on" } else { "every" },
                            "data-every": "{which.name()}",
                            disabled: many == 0,
                            title: format!("{} all {many} listed", said(which, on)),
                            onclick: {
                                let (listed, project) = (listed.clone(), project.clone());
                                move |_| {
                                    let controls = listed.iter().filter_map(|line| match line {
                                        Line::Control(control) if control.envelope.is_some() => Some(control),
                                        _ => None,
                                    });
                                    let actions = switched(&project, which, controls);
                                    if !actions.is_empty() {
                                        execute.call(actions);
                                    }
                                }
                            },
                            "{label(which)}"
                        }
                    }
                }
            }
            div {
                class: "fts-em-lines",
                onwheel: move |event: WheelEvent| {
                    event.prevent_default();
                    let y = match event.delta() {
                        dioxus::html::geometry::WheelDelta::Lines(lines) => lines.y * WHEEL_PX,
                        dioxus::html::geometry::WheelDelta::Pixels(px) => px.y,
                        dioxus::html::geometry::WheelDelta::Pages(pages) => pages.y * room(),
                    };
                    at.set((top + y).clamp(0.0, end));
                },
                if listed.is_empty() {
                    div { class: "fts-em-empty",
                        if !asked.read().words.trim().is_empty() { "Nothing here is called that" }
                        else { "Nothing is automated yet. Set a track to Touch and move its fader while the song plays, or pick Everything to show a lane." }
                    }
                }
                for (n, line) in listed.iter().enumerate().take(last).skip(first) {
                    {
                        let y = n as f64 * LINE - top;
                        match line.clone() {
                            Line::Track(heading) => rsx! {
                                TrackLine {
                                    key: "{heading.strip:?}",
                                    y,
                                    heading: heading.clone(),
                                    on_turn: move |()| {
                                        let mut asked = asked.write();
                                        if !asked.turned.remove(&heading.strip) {
                                            asked.turned.insert(heading.strip);
                                        }
                                    },
                                }
                            },
                            Line::Control(control) => rsx! {
                                ControlLine {
                                    key: "{control.address:?}",
                                    y,
                                    control: control.clone(),
                                    on_switch: {
                                        let (project, control) = (project.clone(), control.clone());
                                        move |which| execute.call(switched(&project, which, [&control]))
                                    },
                                    on_go: {
                                        let project = project.clone();
                                        move |()| execute.call(gone_to(&project, &control))
                                    },
                                }
                            },
                        }
                    }
                }
                if let Some((y, length)) = thumb {
                    div {
                        class: "fts-em-bar",
                        style: "top:{y}px;height:{length}px;",
                        onmousedown: move |event| sliding.set(Some((event.client_coordinates().y, top))),
                    }
                }
            }
        }
    }
}

/// A switch, as its column's head has it.
fn label(which: Switch) -> &'static str {
    match which {
        Switch::Show => "Show",
        Switch::Arm => "Arm",
        Switch::Bypass => "Bypass",
        Switch::Clear => "Clear",
    }
}

/// What a press on `which` does, when it's `on`.
fn said(which: Switch, on: bool) -> &'static str {
    match (which, on) {
        (Switch::Show, false) => "Show",
        (Switch::Show, true) => "Hide",
        (Switch::Arm, false) => "Arm",
        (Switch::Arm, true) => "Disarm",
        (Switch::Bypass, false) => "Bypass",
        (Switch::Bypass, true) => "Play",
        (Switch::Clear, _) => "Clear the points of",
    }
}

#[component]
fn TrackLine(y: f64, heading: Heading, on_turn: EventHandler<()>) -> Element {
    let colour = heading.colour.map_or_else(|| "transparent".into(), |rgb| format!("#{rgb:06x}"));
    let mode = modes::mode_label(heading.mode);
    rsx! {
        div {
            class: "fts-em-line track",
            style: "top:{y}px;",
            "data-envelope-track": "{heading.name}",
            onclick: move |_| on_turn.call(()),
            span { class: "fold", if heading.open { "▾" } else { "▸" } }
            span { class: "swatch", style: "background:{colour};" }
            span { class: "name", "{heading.name}" }
            if let Some(mode) = mode {
                span { class: "mode", style: "color:{modes::mode_colour(heading.mode)};", "{mode}" }
            }
            span { class: "automated", if heading.automated > 0 { "{heading.automated} automated" } }
        }
    }
}

#[component]
fn ControlLine(y: f64, control: Control, on_switch: EventHandler<Switch>, on_go: EventHandler<()>) -> Element {
    let points = match (control.points, control.items) {
        (0, true) => "items".to_owned(),
        (0, false) => String::new(),
        (points, true) => format!("{points} + items"),
        (points, false) => points.to_string(),
    };
    rsx! {
        div {
            class: if control.envelope.is_some() { "fts-em-line" } else { "fts-em-line none" },
            style: "top:{y}px;",
            "data-envelope-line": "{control.name}",
            button { class: "c-name", title: "Go to its lane", onclick: move |_| on_go.call(()), "{control.name}" }
            span { class: "c-points", "{points}" }
            for which in Switch::ALL {
                span { class: "c-switch",
                    if which == Switch::Clear {
                        if which.can(&control) {
                            button {
                                class: "clear",
                                "data-switch": "clear",
                                title: "Clear its points",
                                onclick: move |_| on_switch.call(which),
                                "×"
                            }
                        }
                    } else {
                        button {
                            class: format!("switch {}{}", which.name(), if which.of(&control) { " on" } else { "" }),
                            "data-switch": "{which.name()}",
                            "data-on": "{which.of(&control)}",
                            disabled: !which.can(&control),
                            title: said(which, which.of(&control)),
                            onclick: move |_| on_switch.call(which),
                        }
                    }
                }
            }
        }
    }
}
