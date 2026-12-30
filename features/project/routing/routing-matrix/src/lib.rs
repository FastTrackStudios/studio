//! The routing matrix (REAPER's): the tracks down the side, where sound
//! goes across the top (the master, folders, buses, hardware outputs), and a cell where they
//! meet: a track's folder, a send with its level, or nothing yet.
//!
//! A press on an empty cell sends there; on a send it opens the send, the
//! list its strip has for it (level, pan, mute, where it's taken, and taking
//! it off), and dragged up or down it sets its level; on a track's folder it
//! switches it. A cell whose send would feed back is marked before it's
//! pressed. The arrows move a cursor over the cells, Enter presses one, + and
//! - move a send's level. Every gesture is one `execute` of a named action
//! (`routing.*`), worked out first as plain values ([`model`]).
//!
//! The names stay in place as the cells scroll under them, and only the
//! cells in view are worked out and drawn.

mod model;
#[cfg(test)]
mod tests;

pub use model::{Cell, Head, Matrix, Press, To, Window, action, cell, key_of, level, matrix, nudged, press, says};

use std::rc::Rc;

use actions::Action;
use dioxus::prelude::*;
use mixer_view::components::strip_list::AskList;
use mixer_view_model::{inserts::Ask, sends};
use project::ProjectState;
use routing::SendId;
use track::TrackId;

const STYLE: &str = include_str!("routing_matrix.css");

/// A cell's width and height, the names' width and the header's height, as
/// the style sheet has them: big enough for a finger.
const CELL: (f64, f64) = (68.0, 32.0);
const NAMES: f64 = 200.0;
const HEADER: f64 = 32.0;
/// How far a wheel's line scrolls.
const WHEEL_PX: f64 = 48.0;
/// A press moved less than this is a press, not a drag.
const STILL: f64 = 4.0;

/// Whose list is open.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Listed {
    Send(SendId),
    Sends(TrackId),
}

/// The pointer down on a cell: which (column, row), where in the window,
/// and whether it has moved far enough to be a drag.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Held {
    on: (usize, usize),
    from: (f64, f64),
    /// Where it was last, for a drag that scrolls.
    last: (f64, f64),
    /// The send under it, its gain when pressed and as it's dragged.
    send: Option<(SendId, f64, f64)>,
    dragged: bool,
}

/// The matrix over `project`; every gesture sends its action to `execute`.
#[component]
pub fn RoutingMatrix(project: ProjectState, execute: EventHandler<Vec<Action>>) -> Element {
    let mut filter = use_signal(String::new);
    let mut all = use_signal(|| false);
    let mut listed = use_signal(|| None::<(Listed, (f64, f64))>);
    let mut panel = use_signal(|| None::<Rc<MountedData>>);
    // Where the panel is in the window, as last measured.
    let mut origin = use_signal(|| (0.0, 0.0));
    let mut view = use_signal(|| Window {
        at: (0.0, 0.0),
        room: (960.0 - NAMES, 500.0),
        cell: CELL,
    });
    let mut held = use_signal(|| None::<Held>);
    let mut cursor = use_signal(|| None::<(usize, usize)>);
    let shown = use_memo(use_reactive!(|project| Rc::new(matrix(&project, &filter.read(), all()))));
    let table = shown();
    // A track gone, or the names filtered: never scrolled past the end.
    let window = view().scrolled((0.0, 0.0), &table);
    let (columns, rows) = window.shown(&table);
    let count = match project.routing.sends().len() {
        1 => "1 send".to_owned(),
        n => format!("{n} sends"),
    };
    let under = cursor().filter(|(column, row)| *column < table.columns.len() && *row < table.rows.len());

    let place = move || {
        spawn(async move {
            let Some(mounted) = panel.peek().clone() else { return };
            // Nothing wide: not laid out yet, and said again when it is.
            if let Ok(rect) = mounted.get_client_rect().await
                && rect.size.width > 0.0
            {
                origin.set((rect.origin.x, rect.origin.y));
                let room = (
                    (rect.size.width - NAMES).max(CELL.0),
                    (rect.size.height - 34.0 - HEADER).max(CELL.1),
                );
                if view.peek().room != room {
                    view.write().room = room;
                }
            }
        });
    };
    // A cell pressed: its action, or its list where it was pressed.
    let act = {
        let (project, table) = (project.clone(), table.clone());
        move |(column, row): (usize, usize), at: (f64, f64)| match table.columns[column].id.press(&project, table.rows[row].id) {
            Press::Do(action) => execute.call(vec![action]),
            Press::Open(send) => listed.set(Some((Listed::Send(send), at))),
            Press::List(track) => listed.set(Some((Listed::Sends(track), at))),
            Press::Nothing => {}
        }
    };
    let send_at = {
        let (project, table) = (project.clone(), table.clone());
        move |(column, row): (usize, usize)| match table.columns.get(column)?.id.cell(&project, table.rows.get(row)?.id) {
            Cell::Send(send) if send.audio => Some(send),
            _ => None,
        }
    };
    let set = move |id: SendId, gain: f64| {
        if let Some(action) = action(sends::set_level(id, gain)) {
            execute.call(vec![action]);
        }
    };
    let keys = {
        let (table, send_at, mut act) = (table.clone(), send_at.clone(), act.clone());
        move |event: KeyboardEvent| {
            if table.rows.is_empty() {
                return;
            }
            let last = (table.columns.len() - 1, table.rows.len() - 1);
            let at = under.unwrap_or((0, 0));
            let step = |to: (usize, usize)| Some(if under.is_none() { at } else { to });
            let name = event.key().to_string();
            let to = match name.as_str() {
                "ArrowLeft" => step((at.0.saturating_sub(1), at.1)),
                "ArrowRight" => step(((at.0 + 1).min(last.0), at.1)),
                "ArrowUp" => step((at.0, at.1.saturating_sub(1))),
                "ArrowDown" => step((at.0, (at.1 + 1).min(last.1))),
                "Home" => Some((0, at.1)),
                "End" => Some((last.0, at.1)),
                "PageUp" => Some((at.0, 0)),
                "PageDown" => Some((at.0, last.1)),
                _ => None,
            };
            if let Some(to) = to {
                cursor.set(Some(to));
                view.set(window.showing(to));
            } else {
                let Some(on) = under else { return };
                match name.as_str() {
                    "Enter" | " " => {
                        let left = NAMES + on.0 as f64 * CELL.0 - window.at.0;
                        let top = 34.0 + HEADER + (on.1 + 1) as f64 * CELL.1 - window.at.1;
                        act(on, (left, top));
                    }
                    "+" | "=" | "-" | "_" => {
                        let Some(send) = send_at(on) else { return };
                        set(
                            send.id,
                            nudged(send.gain, matches!(name.as_str(), "+" | "="), event.modifiers().shift()),
                        );
                    }
                    _ => return,
                }
            }
            event.prevent_default();
            event.stop_propagation();
        }
    };
    let moved = {
        let table = table.clone();
        move |event: MouseEvent| {
            let Some(mut now) = held() else { return };
            let at = event.client_coordinates();
            let (dx, dy) = (at.x - now.from.0, at.y - now.from.1);
            if !now.dragged && dx.abs().max(dy.abs()) < STILL {
                return;
            }
            now.dragged = true;
            match &mut now.send {
                Some((_, was, gain)) => *gain = level(*was, -dy, event.modifiers().shift()),
                // Dragged from anywhere else, the matrix scrolls: a finger's.
                None => view.set(view().scrolled((now.last.0 - at.x, now.last.1 - at.y), &table)),
            }
            now.last = (at.x, at.y);
            held.set(Some(now));
        }
    };
    let let_go = {
        let mut act = act.clone();
        move |event: MouseEvent| {
            let Some(was) = held.write().take() else { return };
            if !was.dragged {
                let (at, corner) = (event.client_coordinates(), origin());
                act(was.on, (at.x - corner.0, at.y - corner.1));
            } else if let Some((id, from, gain)) = was.send
                && gain != from
            {
                set(id, gain);
            }
        }
    };
    // The open list as it is now: a send's is gone with it, by whoever takes it off.
    let open = listed().and_then(|(of, at)| match of {
        Listed::Send(id) => Some((sends::send_rows(&project, &sends::row_of(&project, id)?), at)),
        Listed::Sends(track) => project.tracks.get(track).map(|_| (sends::menu(&project, track), at)),
    });
    let room = (window.room.0 + NAMES, window.room.1 + 34.0 + HEADER);

    rsx! {
        style { {STYLE} }
        div {
            class: "fts-rm",
            "data-routing-matrix": "",
            tabindex: "0",
            onmounted: move |event| {
                panel.set(Some(event.data()));
                place();
            },
            onresize: move |_| place(),
            onkeydown: keys,
            onmousemove: moved,
            onmouseup: let_go,
            onmouseleave: move |_| held.set(None),
            div { class: "fts-rm-head",
                input {
                    class: "fts-rm-filter",
                    "data-routing-filter": "",
                    placeholder: "Filter by name",
                    value: "{filter}",
                    oninput: move |event| filter.set(event.value()),
                    // Typed here, never the cells' keys.
                    onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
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
            div {
                class: "fts-rm-table",
                onwheel: {
                    let table = table.clone();
                    move |event: WheelEvent| {
                        event.prevent_default();
                        let (x, y) = match event.delta() {
                            dioxus::html::geometry::WheelDelta::Lines(lines) => (lines.x * WHEEL_PX, lines.y * WHEEL_PX),
                            dioxus::html::geometry::WheelDelta::Pixels(px) => (px.x, px.y),
                            dioxus::html::geometry::WheelDelta::Pages(pages) => (pages.x * window.room.0, pages.y * window.room.1),
                        };
                        // Shift turns the wheel sideways, as everywhere.
                        let by = if event.modifiers().shift() && x == 0.0 { (y, 0.0) } else { (x, y) };
                        view.set(window.scrolled(by, &table));
                    }
                },
                div { class: "fts-rm-corner", "From" }
                div { class: "fts-rm-columns",
                    for n in columns.clone() {
                        {
                            let column = &table.columns[n];
                            let lit = if under.is_some_and(|at| at.0 == n) { "c-to lit" } else { "c-to" };
                            rsx! {
                                span {
                                    key: "{column.id.key()}",
                                    class: lit,
                                    style: "left:{n as f64 * CELL.0 - window.at.0}px;",
                                    title: "{column.name}",
                                    "data-routing-to": "{column.id.key()}",
                                    "{column.name}"
                                }
                            }
                        }
                    }
                }
                div { class: "fts-rm-names",
                    for n in rows.clone() {
                        {
                            let row = &table.rows[n];
                            let lit = if under.is_some_and(|at| at.1 == n) { "c-from lit" } else { "c-from" };
                            rsx! {
                                span {
                                    key: "{key_of(row.id)}",
                                    class: lit,
                                    "data-routing-from": "{key_of(row.id)}",
                                    style: "top:{n as f64 * CELL.1 - window.at.1}px; padding-left:{8 + row.depth.min(6) * 12}px;",
                                    title: "{row.name}",
                                    span { class: "swatch", style: "background:{colour(row.colour)};" }
                                    span { class: "name", "{row.name}" }
                                }
                            }
                        }
                    }
                }
                div { class: "fts-rm-cells",
                    if table.rows.is_empty() {
                        div { class: "fts-rm-empty", if filter.read().trim().is_empty() { "This session has no tracks" } else { "No track's name holds that" } }
                    }
                    for (column, row) in rows.clone().flat_map(|row| columns.clone().map(move |column| (column, row))) {
                        {
                            let (from, to) = (&table.rows[row], &table.columns[column]);
                            let mut there = to.id.cell(&project,from.id);
                            // The level a hand is dragging, before it's let go.
                            if let (Cell::Send(send), Some((id, _, gain))) = (&mut there, held().and_then(|held| held.send))
                                && send.id == id
                            {
                                send.gain = gain;
                            }
                            let (class, text) = look(&there);
                            let lit = if under == Some((column, row)) { " cursor" } else { "" };
                            let send = match &there {
                                Cell::Send(send) if send.audio => Some((send.id, send.gain, send.gain)),
                                _ => None,
                            };
                            rsx! {
                                div {
                                    key: "{key_of(from.id)}:{to.id.key()}",
                                    class: "at{lit}",
                                    style: "left:{column as f64 * CELL.0 - window.at.0}px; top:{row as f64 * CELL.1 - window.at.1}px;",
                                    title: says(&there, &from.name, &to.name),
                                    "data-routing-cell": "{key_of(from.id)}:{to.id.key()}",
                                    "data-routing-state": class,
                                    onmousedown: move |event: MouseEvent| {
                                        let at = event.client_coordinates();
                                        let from = (at.x, at.y);
                                        place();
                                        cursor.set(Some((column, row)));
                                        held.set(Some(Held { on: (column, row), from, last: from, send, dragged: false }));
                                    },
                                    div { class: "cell {class}", "{text}" }
                                }
                            }
                        }
                    }
                }
            }
            if let Some((rows, (left, top))) = open {
                AskList {
                    named: "send",
                    rows: rows.into_iter().map(|row| row.map(&Ask::Edit)).collect::<Vec<_>>(),
                    left,
                    top,
                    room,
                    onpick: move |ask| {
                        if let Ask::Edit(edit) = ask {
                            execute.call(model::actions(edit));
                        }
                    },
                    onchosen: move |()| listed.set(None),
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
