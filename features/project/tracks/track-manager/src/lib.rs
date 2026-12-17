//! The Track Manager (REAPER's): every track as a row of a table, with its
//! number, colour, folder depth, name, whether the arrangement and the
//! mixer show it, mute, solo, arm, input, and how many lanes, items and
//! effects it has.
//!
//! A row is picked as the arrangement's track panel picks one (a press,
//! Shift for a range, Cmd to add or take away), and the pick is the
//! session's track selection. A switch pressed in a picked row switches
//! every picked row the same way, as one step; a name double-clicked is
//! edited where it is. Every gesture is one `execute` of named actions,
//! worked out first as plain values ([`model`]).

mod model;
#[cfg(test)]
mod tests;

pub use model::{Switch, TrackRow, css_colour, filtered, input_words, press, rename, rows, switch};

use actions::Action;
use dioxus::prelude::*;
use project::ProjectState;
use timeline_view_model::gesture::TrackPress;
use track::TrackId;

const STYLE: &str = include_str!("track_manager.css");

/// The table, over `project`, with the session's `selected` tracks
/// marked; every gesture sends its actions to `execute`, one call each.
#[component]
pub fn TrackManager(project: ProjectState, selected: Vec<TrackId>, execute: EventHandler<Vec<Action>>) -> Element {
    let mut filter = use_signal(String::new);
    let mut anchor = use_signal(|| Option::<TrackId>::None);
    let mut editing = use_signal(|| Option::<TrackId>::None);
    let all = rows(&project, &selected);
    let shown = filtered(&all, &filter.read());
    let listed: Vec<TrackId> = shown.iter().map(|row| row.id).collect();
    let count = if shown.len() == all.len() {
        format!("{} tracks", all.len())
    } else {
        format!("{} of {} tracks", shown.len(), all.len())
    };
    let picked = all.iter().filter(|row| row.selected).count();

    rsx! {
        style { {STYLE} }
        div { class: "fts-tm", "data-track-manager": "",
            div { class: "fts-tm-head",
                span { class: "fts-tm-title", "Track Manager" }
                input {
                    class: "fts-tm-filter",
                    "data-track-filter": "",
                    placeholder: "Filter by name",
                    value: "{filter}",
                    oninput: move |event| filter.set(event.value()),
                }
                span { class: "fts-tm-count", "{count}" }
                if picked > 0 {
                    span { class: "fts-tm-count", "· {picked} selected" }
                }
            }
            div { class: "fts-tm-columns",
                span { class: "c-num", "#" }
                span { class: "c-swatch" }
                span { class: "c-name", "Name" }
                span { class: "c-switch", title: "Shown in the arrangement (TCP)", "TCP" }
                span { class: "c-switch", title: "Shown in the mixer", "MIX" }
                span { class: "c-switch", title: "Mute", "M" }
                span { class: "c-switch", title: "Solo", "S" }
                span { class: "c-switch", title: "Record arm", "R" }
                span { class: "c-input", "Input" }
                span { class: "c-count", title: "Take lanes", "Lanes" }
                span { class: "c-count", "Items" }
                span { class: "c-count", "FX" }
            }
            div { class: "fts-tm-rows",
                if shown.is_empty() {
                    div { class: "fts-tm-empty", if all.is_empty() { "This session has no tracks" } else { "No track's name holds that" } }
                }
                for row in shown.iter().cloned() {
                    Row {
                        key: "{row.id.0}",
                        row: row.clone(),
                        editing: editing() == Some(row.id),
                        on_press: {
                            let listed = listed.clone();
                            move |how: TrackPress| {
                                let (action, next) = press(row.id, how, anchor(), &listed);
                                anchor.set(Some(next));
                                execute.call(vec![action]);
                            }
                        },
                        on_switch: {
                            let shown = shown.clone();
                            move |which: Switch| {
                                let actions = switch(&shown, which, row.id);
                                if !actions.is_empty() {
                                    execute.call(actions);
                                }
                            }
                        },
                        on_edit: move |_| editing.set(Some(row.id)),
                        on_rename: {
                            let project = project.clone();
                            move |name: Option<String>| {
                                // Enter ends the edit and the field's blur
                                // follows: one rename, not two.
                                if editing() != Some(row.id) {
                                    return;
                                }
                                editing.set(None);
                                if let Some(action) = name.and_then(|name| rename(&project, row.id, &name)) {
                                    execute.call(vec![action]);
                                }
                            }
                        },
                    }
                }
            }
        }
    }
}

/// How a press with these keys held picks.
fn how(modifiers: Modifiers) -> TrackPress {
    if modifiers.shift() {
        TrackPress::Range
    } else if modifiers.meta() || modifiers.ctrl() {
        TrackPress::Toggle
    } else {
        TrackPress::Only
    }
}

/// One track's row. `on_rename` is told the name typed (none: left as it was).
#[component]
fn Row(
    row: TrackRow,
    editing: bool,
    on_press: EventHandler<TrackPress>,
    on_switch: EventHandler<Switch>,
    on_edit: EventHandler<()>,
    on_rename: EventHandler<Option<String>>,
) -> Element {
    let mut draft = use_signal(|| row.name.clone());
    let indent = row.depth * 14;
    let swatch = row.colour.map_or_else(|| "transparent".to_owned(), css_colour);
    let class = if row.selected { "fts-tm-row picked" } else { "fts-tm-row" };
    let switches: Vec<(Switch, String)> = Switch::ALL
        .iter()
        .map(|which| {
            (
                *which,
                format!("switch {}{}", which.name(), if which.of(&row) { " on" } else { "" }),
            )
        })
        .collect();
    rsx! {
        div {
            class,
            "data-track-row": "{row.id.0}",
            "data-selected": "{row.selected}",
            onclick: move |event| on_press.call(how(event.modifiers())),
            span { class: "c-num", "{row.number}" }
            span { class: "c-swatch", span { class: "swatch", style: "background:{swatch};" } }
            span {
                class: "c-name",
                style: "padding-left:{indent}px;",
                "data-track-name": "{row.id.0}",
                ondoubleclick: move |event| {
                    event.stop_propagation();
                    draft.set(row.name.clone());
                    on_edit.call(());
                },
                if row.folder {
                    span { class: "folder", "▾" }
                }
                if editing {
                    input {
                        class: "fts-tm-rename",
                        "data-track-rename": "{row.id.0}",
                        value: "{draft}",
                        autofocus: true,
                        onclick: move |event| event.stop_propagation(),
                        oninput: move |event| draft.set(event.value()),
                        onkeydown: move |event: KeyboardEvent| match event.key().to_string().as_str() {
                            "Enter" => on_rename.call(Some(draft())),
                            "Escape" => on_rename.call(None),
                            _ => {}
                        },
                        onblur: move |_| on_rename.call(Some(draft())),
                    }
                } else {
                    span { class: "name", "{row.name}" }
                }
            }
            for (which, look) in switches {
                span { class: "c-switch",
                    button {
                        class: "{look}",
                        "data-switch": "{which.name()}",
                        "data-on": "{which.of(&row)}",
                        onclick: move |event| {
                            event.stop_propagation();
                            on_switch.call(which);
                        },
                    }
                }
            }
            span { class: "c-input", "{row.input}" }
            span { class: if row.lanes > 1 { "c-count" } else { "c-count none" }, "{row.lanes}" }
            span { class: if row.items > 0 { "c-count" } else { "c-count none" }, "{row.items}" }
            span { class: if row.effects > 0 { "c-count" } else { "c-count none" }, "{row.effects}" }
        }
    }
}
