//! The marks selected, edited: at the manager's foot and in the inspector.

use actions::Action;
use dioxus::prelude::*;
use project::ProjectState;
use timeline_view_model::song_lanes::kinds::COLOURS;
use window_parts::{Button, Choices, Field, Tone};

use crate::model::{
    End, Kind, Row, coloured, css, gone_to, lane_is_kind, lane_name, lanes, made, moved, numbered, on_lane, place, removed, renamed,
};

/// A field that says what was typed once, on Enter or on being left. What's
/// refused leaves the typing there.
#[component]
pub(crate) fn Typed(
    #[props(into)] value: String,
    #[props(into, default)] placeholder: String,
    /// Found by it (`data-mark-field`).
    #[props(into)]
    mark: String,
    ontyped: EventHandler<String>,
) -> Element {
    let mut typing = use_signal(|| None::<String>);
    let was = value.clone();
    let mut done = move || {
        // Enter ends it and the field may be left after: said once.
        let typed = typing.take().filter(|typed| *typed != was);
        if let Some(typed) = typed {
            ontyped.call(typed);
        }
    };
    let mut left = done.clone();
    rsx! {
        Field {
            "data-mark-field": "{mark}",
            value: typing().unwrap_or(value),
            placeholder,
            oninput: move |typed| typing.set(Some(typed)),
            onenter: move |()| done(),
            onleave: move |()| left(),
        }
    }
}

/// What `rows` (the marks selected) are, each part changed where it's shown:
/// one mark's kind, name, number and place; the lane and colour of them all.
#[component]
pub fn MarkEditor(project: ProjectState, rows: Vec<Row>, execute: EventHandler<Vec<Action>>) -> Element {
    // Why the last thing asked for wasn't done, for the marks it was asked of.
    let mut refused = use_signal(|| None::<(Vec<Row>, &'static str)>);
    let mut asked = {
        let rows = rows.clone();
        move |actions: Result<Vec<Action>, &'static str>| match actions {
            Ok(actions) => {
                refused.set(None);
                if !actions.is_empty() {
                    execute.call(actions);
                }
            }
            Err(why) => refused.set(Some((rows.clone(), why))),
        }
    };
    let why = refused().filter(|(of, _)| *of == rows).map(|(_, why)| why);
    let Some(first) = rows.first().cloned() else { return rsx! {} };
    let one = (rows.len() == 1).then(|| first.clone());
    let lane_list = lanes(&project.marks, &[]);
    let on: Vec<usize> = lane_list
        .iter()
        .enumerate()
        .filter(|(_, lane)| rows.iter().any(|row| row.lane == lane.lane))
        .map(|(n, _)| n)
        .collect();
    let colour = rows.iter().all(|row| row.colour == first.colour).then_some(first.colour);
    let (for_lane, for_colour, for_remove) = (rows.clone(), rows.clone(), rows.clone());
    let many = rows.len();
    rsx! {
        div { class: "fts-me", "data-mark-editor": "",
            if let Some(row) = one {
                Choices {
                    mark: "kind",
                    names: row.kind.others().iter().map(|kind| kind.label().to_owned()).collect::<Vec<_>>(),
                    lit: row.kind.others().iter().position(|kind| *kind == row.kind).into_iter().collect::<Vec<_>>(),
                    onpick: {
                        let (row, marks, mut asked) = (row.clone(), project.marks.clone(), asked.clone());
                        move |n: usize| asked(made(&marks, &row, row.kind.others()[n]))
                    },
                }
                div { class: "line",
                    // A role is its marker's name: there's no label beside it.
                    if !matches!(row.kind, Kind::Role(_)) {
                        label { class: "wide",
                            span { "Name" }
                            Typed {
                                value: row.name.clone(),
                                mark: "name",
                                ontyped: {
                                    let (row, mut asked) = (row.clone(), asked.clone());
                                    move |typed: String| asked(Ok(renamed(&row, &typed)))
                                },
                            }
                        }
                    }
                    label {
                        span { "#" }
                        Typed {
                            value: row.number.map(|number| number.to_string()).unwrap_or_default(),
                            mark: "number",
                            ontyped: {
                                let (row, mut asked) = (row.clone(), asked.clone());
                                move |typed: String| asked(numbered(&row, &typed))
                            },
                        }
                    }
                    for (end, label, at) in [(End::Start, if row.end.is_some() { "Start" } else { "At" }, Some(row.start)), (End::End, "End", row.end)] {
                        if let Some(at) = at {
                            label {
                                span { "{label}" }
                                Typed {
                                    value: place(&project.tempo, at),
                                    mark: if end == End::Start { "start" } else { "end" },
                                    ontyped: {
                                        let (row, tempo, mut asked) = (row.clone(), project.tempo.clone(), asked.clone());
                                        move |typed: String| asked(moved(&tempo, &row, end, &typed))
                                    },
                                }
                            }
                        }
                    }
                }
            } else {
                span { class: "several", "{many} marks" }
            }
            // A section's lane is what makes it one: its kind picks it.
            if !rows.iter().any(lane_is_kind) && lane_list.len() > 1 {
                Choices {
                    mark: "lane",
                    names: lane_list.iter().map(|lane| lane_name(&project.marks, lane.lane)).collect::<Vec<_>>(),
                    lit: on,
                    onpick: move |n: usize| asked(Ok(on_lane(&for_lane, u32::try_from(n).unwrap_or(0)))),
                }
            }
            div { class: "line",
                for rgb in COLOURS {
                    button {
                        key: "{rgb}",
                        class: if colour == Some(Some(rgb)) { "swatch lit" } else { "swatch" },
                        "data-mark-colour": "{rgb:06x}",
                        title: format!("Colour #{rgb:06x}"),
                        style: "background:{css(Some(rgb))};",
                        onclick: {
                            let rows = for_colour.clone();
                            move |_| execute.call(coloured(&rows, Some(rgb)))
                        },
                    }
                }
                Button {
                    bar: true,
                    disabled: colour == Some(None),
                    "data-mark-colour": "none",
                    title: "The ruler's own colour",
                    onpress: move |()| execute.call(coloured(&for_colour, None)),
                    "Default"
                }
                span { class: "gap" }
                Button { bar: true, "data-mark-go": "", title: "Move the song there", onpress: move |()| execute.call(gone_to(&first)), "Go to" }
                Button { bar: true, tone: Tone::Quiet, "data-mark-remove": "", onpress: move |()| execute.call(removed(&for_remove)), "Delete" }
            }
            if let Some(why) = why {
                span { class: "fts-w-warn", "data-mark-refused": "", "{why}" }
            }
        }
    }
}
