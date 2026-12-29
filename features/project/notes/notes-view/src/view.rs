//! The notes panel's face.

use dioxus::prelude::*;
use marker::{MarkId, PointOfInterestAction, PointsOfInterest};

use crate::model::{self, Row};

const GROUND: &str = "#16181c";
const LINE: &str = "#2a2d33";
const INK: &str = "#d4d7dd";
const DIM: &str = "#8b9099";
const LIT: &str = "#3b82f6";

/// The song's review notes: `points`, the playhead at `playhead` seconds
/// (where a new note goes), the marks' ids in use (`taken`, so a new note's
/// is fresh). Each gesture's action is `on_action`'s; a press on a note's
/// time is `on_go`'s (the playhead there).
#[component]
pub fn NotesPanel(
    points: PointsOfInterest,
    playhead: f64,
    taken: Vec<MarkId>,
    on_action: EventHandler<PointOfInterestAction>,
    on_go: EventHandler<f64>,
) -> Element {
    let shown = model::shown(&points);
    let clear = model::cleared(&shown);
    let count = if shown.rows.is_empty() {
        "No notes yet".to_owned()
    } else {
        format!("{} open of {}", shown.open, shown.rows.len())
    };
    rsx! {
        div { "data-notes-panel": "", style: "width:100%; height:100%; display:flex; flex-direction:column; background:{GROUND}; color:{INK}; font-size:12px; min-width:0;",
            div { style: "flex:none; height:32px; display:flex; align-items:center; gap:8px; padding:0 10px; border-bottom:1px solid {LINE};",
                span { style: "font-weight:600; font-size:13px;", "Notes" }
                span { style: "color:{DIM}; font-size:11px; flex:1 1 0; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{count}" }
                if let Some(clear) = clear {
                    div {
                        "data-notes-clear": "",
                        title: "Take the done notes off",
                        style: "flex:none; height:20px; padding:0 8px; display:flex; align-items:center; border-radius:5px; border:1px solid {LINE}; color:{DIM}; cursor:pointer;",
                        onclick: move |_| on_action.call(clear.clone()),
                        "Clear done"
                    }
                }
                div {
                    "data-notes-add": "",
                    title: "A note where the playhead is",
                    style: "flex:none; height:20px; padding:0 8px; display:flex; align-items:center; border-radius:5px; background:{LIT}; color:#ffffff; cursor:pointer;",
                    onclick: {
                        let taken = taken.clone();
                        move |_| on_action.call(model::add(playhead, taken.iter().copied()))
                    },
                    "+ Note"
                }
            }
            div { style: "flex:1 1 0; min-height:0; overflow-y:auto; display:flex; flex-direction:column;",
                for row in shown.rows {
                    NoteRow { key: "{row.id.0}", row, on_action, on_go }
                }
            }
        }
    }
}

/// One note: its tick, its time (a press goes there), its text, and its ×.
#[component]
fn NoteRow(row: Row, on_action: EventHandler<PointOfInterestAction>, on_go: EventHandler<f64>) -> Element {
    let tick_bg = if row.done { LIT } else { "transparent" };
    let text_ink = if row.done { DIM } else { INK };
    let strike = if row.done { "line-through" } else { "none" };
    let (ticking, typing, removing) = (row.clone(), row.clone(), row.clone());
    rsx! {
        div { "data-note": "{row.id.0}", "data-done": "{row.done}", style: "flex:none; display:flex; align-items:flex-start; gap:8px; padding:7px 10px; border-bottom:1px solid {LINE};",
            div {
                title: if row.done { "Done: press to open it again" } else { "Press when it's checked" },
                style: "flex:none; width:14px; height:14px; margin-top:2px; border-radius:4px; border:1px solid {LIT}; background:{tick_bg}; cursor:pointer;",
                onclick: move |_| on_action.call(model::ticked(&ticking)),
            }
            div {
                title: "Go there",
                style: "flex:none; min-width:52px; color:{LIT}; font-variant-numeric:tabular-nums; cursor:pointer; padding-top:1px;",
                onclick: move |_| on_go.call(row.at),
                "{row.time}"
            }
            input {
                "data-note-text": "{row.id.0}",
                r#type: "text",
                value: "{row.note}",
                placeholder: "What to check here",
                style: "flex:1 1 0; min-width:0; background:transparent; border:none; color:{text_ink}; text-decoration:{strike}; font-size:12px; padding:1px 0;",
                onkeydown: move |event| event.stop_propagation(),
                onkeyup: move |event| event.stop_propagation(),
                onchange: move |event| {
                    if let Some(action) = model::typed(&typing, &event.value()) {
                        on_action.call(action);
                    }
                },
            }
            div {
                title: "Take it off",
                style: "flex:none; color:{DIM}; cursor:pointer; padding:0 2px;",
                onclick: move |_| on_action.call(model::removed(&removing)),
                "×"
            }
        }
    }
}
