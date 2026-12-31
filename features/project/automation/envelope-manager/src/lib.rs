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
//! An envelope whose effect hasn't the parameter (any more) moves nothing:
//! its line says so, and has it pointed at another of the track's effects'
//! parameters, or removed. One of an effect whose chain plays as one can't
//! be automated: its line says so, and it's given no lane.
//!
//! Only the lines in sight are drawn, so a song of 200 tracks lists as fast
//! as a small one.

mod model;
#[cfg(test)]
mod tests;

pub use model::{Asked, Control, Heading, Line, Switch, gone_to, lines, pointed, removed, switched, unwritten};

use std::rc::Rc;

use actions::Action;
use dioxus::prelude::*;
use effect_chains::BlockId;
use mixer_view_model::{modes, passes};
use parameters::Parameter;
use project::{ProjectState, Unwritten};
use timeline_view_model::envelope_name;
use window_parts::{Button, Choices, Field, Parts, Tone};

/// What the list may hold: only what's automated, or all that can be.
const WHICH: [&str; 2] = ["With points", "Everything"];
const STYLE: &str = include_str!("envelope_manager.css");

/// A line's height and the head's, as the style sheet has them.
const LINE: f64 = 26.0;
const HEAD: f64 = 40.0 + 24.0;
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
    // What was listed before another parameter was picked for an envelope.
    let mut before = use_signal(|| (Asked::default(), 0.0));
    let mut at = use_signal(|| 0.0_f64);
    let mut room = use_signal(|| 520.0_f64);
    let mut panel = use_signal(|| None::<Rc<MountedData>>);
    let mut sliding = use_signal(|| None::<(f64, f64)>);
    let all = use_memo(use_reactive!(|project| Rc::new(lines(&project, &asked.read(), &|block| {
        parameters.call(block)
    }))));
    // What each line's gestures are worked out against: shared, not copied for each.
    let project = Rc::new(project);
    let pointing = asked
        .read()
        .pointed(&project)
        .map(|envelope| (envelope.id, envelope_name(&project, &envelope.target)));
    let picking = pointing.as_ref().map(|(id, _)| *id);
    let mut back = move || {
        let (was, top) = before.peek().clone();
        asked.set(was);
        at.set(top);
    };
    let listed = all();
    let end = (listed.len() as f64 * LINE - room()).max(0.0);
    let top = at().clamp(0.0, end);
    let first = (top / LINE) as usize;
    let last = (first + (room() / LINE) as usize + 1 + SPARE).min(listed.len());
    let controls = listed.iter().filter_map(|line| match line {
        Line::Control(control) => Some(control),
        Line::Track(_) => None,
    });
    let count = counted(
        controls.clone().count(),
        listed.len(),
        controls.clone().filter(|control| control.gone).count(),
    );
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
            .filter(|control| control.envelope.is_some() && which.can(control, None))
            .collect();
        (which, !of.is_empty() && of.iter().all(|control| which.of(control)), of.len())
    });

    rsx! {
        Parts {}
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
                span { class: "fts-em-title",
                    if let Some((_, name)) = &pointing { "Point “{name}” at" } else { "Automation" }
                }
                Field {
                    style: "flex:0 1 240px;",
                    "data-envelope-filter": "",
                    placeholder: if pointing.is_some() { "Find effect or parameter" } else { "Find track, effect or parameter" },
                    value: asked.read().words.clone(),
                    oninput: move |words| {
                        asked.write().words = words;
                        at.set(0.0);
                    },
                }
                if pointing.is_some() {
                    Button { "data-point-cancel": "", onpress: move |()| back(), "Cancel" }
                } else {
                    Choices {
                        names: WHICH.map(String::from).to_vec(),
                        lit: vec![usize::from(asked.read().all)],
                        mark: "envelopes",
                        onpick: move |which| {
                            let words = asked.peek().words.clone();
                            asked.set(Asked { words, all: which == 1, ..Asked::default() });
                            at.set(0.0);
                        },
                    }
                }
                span { class: "fts-em-count", "{count}" }
            }
            div { class: "fts-em-columns",
                span { class: "c-name", "Name" }
                span { class: "c-points", "Points" }
                for (which, on, many) in heads {
                    span { class: "c-switch",
                        Button {
                            bar: true,
                            tone: Tone::Quiet,
                            "data-every": "{which.name()}",
                            disabled: many == 0,
                            title: format!("{} all {many} listed", said(which, on)),
                            onpress: {
                                let (listed, project) = (listed.clone(), project.clone());
                                move |()| {
                                    let controls = listed.iter().filter_map(|line| match line {
                                        Line::Control(control) if control.envelope.is_some() => Some(control),
                                        _ => None,
                                    });
                                    let actions = switched(&project, which, controls, &|block| parameters.call(block));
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
                        else if pointing.is_some() { "Every parameter this track's effects list is automated already" }
                        else { "Nothing is automated yet. Set a track to Touch and move its fader while the song plays, or pick Everything to show a lane." }
                    }
                }
                for (n, line) in listed.iter().enumerate().take(last).skip(first) {
                    {
                        let y = n as f64 * LINE - top;
                        match (line.clone(), picking) {
                            (Line::Track(heading), _) => rsx! {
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
                            (Line::Control(control), Some(id)) => rsx! {
                                button {
                                    key: "{control.address:?}",
                                    class: "fts-em-line place",
                                    style: "top:{y}px;",
                                    "data-envelope-place": "{control.name}",
                                    onclick: move |_| {
                                        execute.call(pointed(id, &control));
                                        back();
                                    },
                                    "{control.name}"
                                }
                            },
                            (Line::Control(control), None) => rsx! {
                                ControlLine {
                                    key: "{control.address:?}",
                                    y,
                                    control: control.clone(),
                                    unwritten: unwritten(&project, &control.address, &|block| parameters.call(block)),
                                    on_switch: {
                                        let (project, control) = (project.clone(), control.clone());
                                        move |which| execute.call(switched(&project, which, [&control], &|block| parameters.call(block)))
                                    },
                                    on_go: {
                                        let (project, control) = (project.clone(), control.clone());
                                        move |()| execute.call(gone_to(&project, &control, &|block| parameters.call(block)))
                                    },
                                    on_point: {
                                        let envelope = control.envelope;
                                        move |()| {
                                            before.set((asked.peek().clone(), top));
                                            asked.set(Asked { pointing: envelope, ..Asked::default() });
                                            at.set(0.0);
                                        }
                                    },
                                    on_remove: move |confirmed| execute.call(if confirmed { model::confirmed(&control) } else { removed(&control) }),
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

/// How much is listed: its parameters, or its tracks with every one shut;
/// and how many of them move nothing.
fn counted(parameters: usize, lines: usize, gone: usize) -> String {
    let many = match (parameters, lines) {
        (0, 1) => "1 track".to_owned(),
        (0, 2..) => format!("{lines} tracks"),
        (1, _) => "1 parameter".to_owned(),
        _ => format!("{parameters} parameters"),
    };
    match gone {
        0 => many,
        1 => format!("{many}, 1 moves nothing"),
        _ => format!("{many}, {gone} move nothing"),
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
fn ControlLine(
    y: f64,
    control: Control,
    unwritten: Option<Unwritten>,
    on_switch: EventHandler<Switch>,
    on_go: EventHandler<()>,
    on_point: EventHandler<()>,
    on_remove: EventHandler<bool>,
) -> Element {
    let mut pending = use_signal(|| None);
    let lane = (control.envelope, control.points, control.items);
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
            if control.gone {
                span { class: "gone", "not in the effect any more" }
            } else if unwritten == Some(Unwritten::Locked) {
                span { class: "why", "fader locked" }
            } else if unwritten == Some(Unwritten::InChain) {
                span { class: "why", title: passes::PLAYS_AS_ONE, "its chain plays as one" }
            }
            span { class: "c-points", "{points}" }
            if control.gone {
                span { class: "c-gone",
                    if pending() == Some(lane) {
                        Button { bar: true, "data-confirm-remove": "", title: "Remove the lane and all its automation", onpress: move |()| {
                            pending.set(None);
                            on_remove.call(true);
                        }, "Delete lane" }
                        Button { bar: true, "data-cancel-remove": "", onpress: move |()| pending.set(None), "Cancel" }
                    } else {
                        Button { bar: true, "data-point": "", title: "Keep the points and choose a different parameter", onpress: move |()| on_point.call(()), "Point at…" }
                        Button { bar: true, tone: Tone::Quiet, "data-remove": "", title: "Remove this lane", onpress: move |()| {
                            if control.points != 0 || control.items {
                                pending.set(Some(lane));
                            } else {
                                on_remove.call(false);
                            }
                        }, "Remove" }
                    }
                }
            }
            for which in Switch::ALL.into_iter().filter(|_| !control.gone) {
                span { class: "c-switch",
                    if which == Switch::Clear {
                        if which.can(&control, unwritten) {
                            Button {
                                bar: true,
                                tone: Tone::Quiet,
                                "data-switch": "clear",
                                title: "Clear its points",
                                onpress: move |()| on_switch.call(which),
                                "×"
                            }
                        }
                    } else {
                        button {
                            class: format!("switch {}{}", which.name(), if which.of(&control) { " on" } else { "" }),
                            "data-switch": "{which.name()}",
                            "data-on": "{which.of(&control)}",
                            disabled: !which.can(&control, unwritten),
                            title: said(which, which.of(&control)),
                            onclick: move |_| on_switch.call(which),
                        }
                    }
                }
            }
        }
    }
}
