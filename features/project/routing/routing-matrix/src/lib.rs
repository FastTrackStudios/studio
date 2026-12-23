//! The routing matrix (REAPER's): the tracks down the side, where sound
//! goes across the top (the master, folders, buses), and a cell where they
//! meet: a track's folder, a send with its level, or nothing yet.
//!
//! A press on an empty cell sends there; on a send it opens the send, the
//! list its strip has for it (level, pan, mute, where it's taken, and taking
//! it off); on a track's folder it switches it. A cell whose send would feed
//! back is marked before it's pressed. Every gesture is one `execute` of a
//! named action (`routing.*`), worked out first as plain values ([`model`]).

mod model;
#[cfg(test)]
mod tests;

pub use model::{Cell, Head, Matrix, Press, action, cell, key_of, matrix, press, says};

use std::rc::Rc;

use actions::Action;
use dioxus::prelude::*;
use mixer::StripId;
use mixer_view::components::strip_list::StripList;
use mixer_view_model::sends;
use project::ProjectState;
use routing::SendId;

const STYLE: &str = include_str!("routing_matrix.css");

/// A send's list, open: whose, where it was asked for in the matrix, and
/// how much room the matrix has.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Opened {
    id: SendId,
    at: (f64, f64),
    room: (f64, f64),
}

/// The matrix over `project`; every gesture sends its action to `execute`.
#[component]
pub fn RoutingMatrix(project: ProjectState, execute: EventHandler<Vec<Action>>) -> Element {
    let mut filter = use_signal(String::new);
    let mut all = use_signal(|| false);
    let mut opened = use_signal(|| None::<Opened>);
    let mut panel = use_signal(|| None::<Rc<MountedData>>);
    let shown = use_memo(use_reactive!(|project| matrix(&project, &filter.read(), all())));
    let shown = shown.read();
    let count = format!("{} sends", project.routing.sends().len());
    // The open send as it is now: gone with it, by whoever takes it off.
    let open = opened().and_then(|opened| Some((opened, sends::row_of(&project, opened.id)?)));

    rsx! {
        style { {STYLE} }
        div {
            class: "fts-rm",
            "data-routing-matrix": "",
            onmounted: move |event| panel.set(Some(event.data())),
            div { class: "fts-rm-head",
                span { class: "fts-rm-title", "Routing Matrix" }
                input {
                    class: "fts-rm-filter",
                    "data-routing-filter": "",
                    placeholder: "Filter by name",
                    value: "{filter}",
                    oninput: move |event| filter.set(event.value()),
                }
                button {
                    class: if all() { "fts-rm-all on" } else { "fts-rm-all" },
                    "data-routing-all": "{all}",
                    title: "A column for every track, not only for folders and buses",
                    onclick: move |_| all.toggle(),
                    "Every track"
                }
                span { class: "fts-rm-count", "{count}" }
            }
            div { class: "fts-rm-table",
                div { class: "fts-rm-columns",
                    span { class: "c-from", "From" }
                    for column in shown.columns.iter() {
                        span { key: "{key_of(column.id)}", class: "c-to", title: "{column.name}", "data-routing-to": "{key_of(column.id)}", "{column.name}" }
                    }
                }
                div { class: "fts-rm-rows",
                    if shown.rows.is_empty() {
                        div { class: "fts-rm-empty", if filter.read().trim().is_empty() { "This session has no tracks" } else { "No track's name holds that" } }
                    }
                    for (row, cells) in shown.rows.iter().cloned().zip(shown.cells.iter().cloned()) {
                        Row {
                            key: "{key_of(row.id)}",
                            columns: shown.columns.clone(),
                            cells,
                            onpress: {
                                let from = row.id;
                                let project = project.clone();
                                move |(to, (x, y)): (StripId, (f64, f64))| match press(&project, from, to) {
                                    Press::Do(action) => execute.call(vec![action]),
                                    // Where the matrix is in the window is asked as it opens: it floats.
                                    Press::Open(id) => {
                                        let Some(mounted) = panel.peek().clone() else { return };
                                        spawn(async move {
                                            if let Ok(rect) = mounted.get_client_rect().await {
                                                let (at, room) = ((x - rect.origin.x, y - rect.origin.y), (rect.size.width, rect.size.height));
                                                opened.set(Some(Opened { id, at, room }));
                                            }
                                        });
                                    }
                                    Press::Nothing => {}
                                }
                            },
                            row,
                        }
                    }
                }
            }
            if let Some((opened_at, send)) = open {
                StripList {
                    named: "send",
                    rows: sends::send_rows(&send),
                    left: opened_at.at.0,
                    top: opened_at.at.1,
                    room: opened_at.room,
                    onpick: move |edit| {
                        if let Some(action) = action(edit) {
                            execute.call(vec![action]);
                        }
                    },
                    onchosen: move |()| opened.set(None),
                }
            }
        }
    }
}

/// One track's row: its name, and a cell under each column. `onpress` is
/// told the column pressed and where the pointer was in the window.
#[component]
fn Row(row: Head, columns: Vec<Head>, cells: Vec<Cell>, onpress: EventHandler<(StripId, (f64, f64))>) -> Element {
    let from = key_of(row.id);
    rsx! {
        div { class: "fts-rm-row", "data-routing-from": "{from}",
            span { class: "c-from", style: "padding-left:{8 + row.depth * 14}px;",
                span { class: "swatch", style: "background:{colour(row.colour)};" }
                span { class: "name", "{row.name}" }
            }
            for (column, cell) in columns.iter().zip(&cells) {
                {
                    let to = column.id;
                    let (class, text) = look(cell);
                    let title = says(cell, &row.name, &column.name);
                    rsx! {
                        span { key: "{key_of(to)}", class: "c-to",
                            div {
                                class: "cell {class}",
                                "data-routing-cell": "{from}:{key_of(to)}",
                                "data-routing-state": class,
                                title,
                                onclick: move |event: MouseEvent| {
                                    let at = event.client_coordinates();
                                    onpress.call((to, (at.x, at.y)));
                                },
                                "{text}"
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A track's colour as CSS.
fn colour(colour: Option<u32>) -> String {
    colour.map_or_else(|| "transparent".to_owned(), |colour| format!("#{:06x}", colour & 0x00ff_ffff))
}

/// How a cell looks (its class, its state's name) and what's written in it.
fn look(cell: &Cell) -> (&'static str, String) {
    match cell {
        Cell::Nothing => ("nothing", String::new()),
        Cell::Parent { on: true } => ("parent", "●".to_owned()),
        Cell::Parent { on: false } => ("parent-off", "○".to_owned()),
        Cell::Send(send) => {
            let class = match (send.muted, send.onto) {
                (true, _) => "send-muted",
                (false, Some(_)) => "send-aside",
                (false, None) => "send",
            };
            (
                class,
                if send.audio {
                    mixer_view_model::db_label(send.gain)
                } else {
                    "MIDI".to_owned()
                },
            )
        }
        Cell::Several(count) => ("several", format!("{count}×")),
        Cell::Open => ("open", String::new()),
        Cell::FeedsBack => ("feeds-back", String::new()),
    }
}
