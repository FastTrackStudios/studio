//! The Project Media Bay (REAPER's Project Bay, media tab): every media
//! file the session uses (its items' and takes' sources: audio, video,
//! MIDI files), and the media files in its media folders nothing uses.
//! Each row says the file's name, kind, length, channels, rate, size, how
//! many items and tracks use it, and whether it's here (online, played by
//! its proxy, or offline).
//!
//! Sorted by any column, searched, shown by kind (or only the unused, or
//! only the offline). A picked row's items can be selected, its file
//! replaced across them (one step), renamed (on disk, its items following)
//! or its items removed from the session (the file stays); a file nothing
//! uses can be deleted from disk, asked twice. What the disk holds is
//! looked at by [`disk::scan`] on a thread of the window's choosing, never
//! its own; the bay only draws what that found ([`Scan`]).

pub mod disk;
mod model;
#[cfg(test)]
mod tests;

pub use model::{
    Column, Facts, Header, Kind, MediaRow, Scan, Show, State, Usage, clock, filtered, rate, remove_from_project, renamed, replace, rows,
    select_items, size, sort, uses,
};

use actions::Action;
use dioxus::prelude::*;
use item::Items;
use project::ProjectState;

const STYLE: &str = include_str!("media_bay.css");

/// What the picked row's tools are doing.
#[derive(Debug, Clone, PartialEq)]
enum Tool {
    /// Choosing the file to play instead.
    Replace,
    /// Typing a new name.
    Rename,
    /// Asked once to remove its items from the session.
    Remove,
    /// Asked once to delete it from disk.
    Delete,
}

/// The bay over `project`'s media, with what `scan` found on disk. Every
/// gesture on the session sends its actions to `execute`, one call each;
/// a rename asks `on_rename` (from, to) to rename the file on disk, then
/// relink; a deletion asks `on_delete` to delete files nothing uses.
#[component]
pub fn MediaBay(
    project: ProjectState,
    scan: Scan,
    execute: EventHandler<Vec<Action>>,
    on_rename: EventHandler<(String, String)>,
    on_delete: EventHandler<Vec<String>>,
) -> Element {
    let mut text = use_signal(String::new);
    let mut show = use_signal(|| Show::All);
    let mut order = use_signal(|| (Column::Name, true));
    let mut picked = use_signal(|| Option::<String>::None);
    let mut tool = use_signal(|| Option::<Tool>::None);
    let mut clearing = use_signal(|| false);
    let all = rows(&project, &scan);
    let mut shown = filtered(&all, &text.read(), show());
    let (column, rising) = order();
    sort(&mut shown, column, rising);
    let unused: Vec<String> = all.iter().filter(|row| !row.used()).map(|row| row.id.clone()).collect();
    let bytes: u64 = all.iter().filter_map(|row| row.size).sum();
    let count = if shown.len() == all.len() {
        format!("{} files", all.len())
    } else {
        format!("{} of {} files", shown.len(), all.len())
    };
    let total = if bytes > 0 { format!(" · {}", size(bytes)) } else { String::new() };
    let checking = !scan.done;
    let chosen = picked().and_then(|id| all.iter().find(|row| row.id == id).cloned());

    rsx! {
        style { {STYLE} }
        div { class: "fts-mb", "data-media-bay": "",
            div { class: "fts-mb-head",
                span { class: "fts-mb-title", "Project Media" }
                input {
                    class: "fts-mb-filter",
                    "data-media-filter": "",
                    placeholder: "Search files",
                    value: "{text}",
                    oninput: move |event| text.set(event.value()),
                }
                div { class: "fts-mb-chips",
                    for each in Show::ALL {
                        button {
                            class: if show() == each { "chip lit" } else { "chip" },
                            "data-media-show": "{each.label()}",
                            onclick: move |_| show.set(each),
                            "{each.label()}"
                        }
                    }
                }
                span { class: "fts-mb-count", "{count}{total}" }
                if checking {
                    span { class: "fts-mb-count", "· looking at the disk…" }
                }
                if !unused.is_empty() {
                    button {
                        class: if clearing() { "act danger armed" } else { "act danger" },
                        "data-media-delete-unused": "",
                        onclick: {
                            let unused = unused.clone();
                            move |_| {
                                if clearing() {
                                    clearing.set(false);
                                    on_delete.call(unused.clone());
                                } else {
                                    clearing.set(true);
                                }
                            }
                        },
                        if clearing() { "Move {unused.len()} files to “{media::ASIDE}”?" } else { "Clear unused ({unused.len()})…" }
                    }
                }
            }
            div { class: "fts-mb-columns",
                for each in Column::ALL {
                    span {
                        class: "col {column_class(each)}",
                        "data-media-sort": "{each.label()}",
                        onclick: move |_| {
                            let (now, rising) = order();
                            order.set((each, if now == each { !rising } else { true }));
                        },
                        "{each.label()}"
                        if column == each {
                            span { class: "arrow", if rising { "▲" } else { "▼" } }
                        }
                    }
                }
            }
            div { class: "fts-mb-rows",
                if shown.is_empty() {
                    div { class: "fts-mb-empty",
                        if all.is_empty() { "This session plays no media" } else { "No file matches" }
                    }
                }
                for row in shown {
                    Line {
                        key: "{row.id}",
                        picked: picked() == Some(row.id.clone()),
                        row: row.clone(),
                        on_pick: move |id: String| {
                            picked.set(Some(id));
                            tool.set(None);
                        },
                    }
                }
            }
            if let Some(row) = chosen {
                Tools {
                    key: "{row.id}",
                    row: row.clone(),
                    items: project.items.clone(),
                    others: all.iter().filter(|other| other.id != row.id && other.kind == row.kind).map(|other| other.id.clone()).collect::<Vec<_>>(),
                    tool,
                    execute,
                    on_rename,
                    on_delete,
                }
            }
        }
    }
}

/// A column's class, for its width.
fn column_class(column: Column) -> &'static str {
    match column {
        Column::Name => "c-name",
        Column::Kind => "c-kind",
        Column::Length => "c-length",
        Column::Channels => "c-ch",
        Column::Rate => "c-rate",
        Column::Size => "c-size",
        Column::Uses => "c-uses",
        Column::State => "c-state",
    }
}

/// One file's row.
#[component]
fn Line(row: MediaRow, picked: bool, on_pick: EventHandler<String>) -> Element {
    let class = match (picked, row.used()) {
        (true, _) => "fts-mb-row picked",
        (false, true) => "fts-mb-row",
        (false, false) => "fts-mb-row unused",
    };
    let length = row.header.map_or_else(|| "—".to_owned(), |header| clock(header.seconds));
    let channels = row.header.map_or_else(|| "—".to_owned(), |header| header.channels.to_string());
    let hz = row.header.map_or_else(|| "—".to_owned(), |header| rate(header.rate));
    let bytes = row.size.map_or_else(|| "—".to_owned(), size);
    let used = if row.used() {
        format!("{} · {}", row.items.len(), row.tracks.len())
    } else {
        "unused".to_owned()
    };
    let state = if row.used() { row.state.label() } else { "Unused" };
    let dot = if row.used() {
        row.state.label().to_lowercase()
    } else {
        "unused".to_owned()
    };
    let id = row.id.clone();
    rsx! {
        div { class, "data-media-row": "{row.id}", onclick: move |_| on_pick.call(id.clone()),
            span { class: "c-name",
                span { class: "name", "{row.name}" }
                span { class: "folder", "{row.folder}" }
            }
            span { class: "c-kind", span { class: "badge", "{row.kind.label()}" } }
            span { class: "c-length", "{length}" }
            span { class: "c-ch", "{channels}" }
            span { class: "c-rate", "{hz}" }
            span { class: "c-size", "{bytes}" }
            span { class: "c-uses", title: "items · tracks", "{used}" }
            span { class: "c-state", span { class: "dot {dot}" } "{state}" }
        }
    }
}

/// The picked file's tools, along the bay's foot.
#[component]
fn Tools(
    row: MediaRow,
    items: Items,
    others: Vec<String>,
    tool: Signal<Option<Tool>>,
    execute: EventHandler<Vec<Action>>,
    on_rename: EventHandler<(String, String)>,
    on_delete: EventHandler<Vec<String>>,
) -> Element {
    let mut search = use_signal(String::new);
    let mut draft = use_signal(|| row.name.clone());
    let now = tool();
    let wanted = search.read().trim().to_lowercase();
    let offered: Vec<String> = others
        .iter()
        .filter(|other| wanted.is_empty() || other.to_lowercase().contains(&wanted))
        .take(200)
        .cloned()
        .collect();
    let (selecting, removing, replacing, renaming) = (row.clone(), row.clone(), row.clone(), row.clone());
    let (deleting, typed) = (row.id.clone(), row.clone());
    let uses = format!("{} items on {} tracks", row.items.len(), row.tracks.len());

    rsx! {
        div { class: "fts-mb-tools", "data-media-tools": "{row.id}",
            if now == Some(Tool::Replace) {
                div { class: "fts-mb-picker", "data-media-picker": "",
                    input {
                        class: "fts-mb-filter",
                        placeholder: "Play which file instead?",
                        value: "{search}",
                        autofocus: true,
                        oninput: move |event| search.set(event.value()),
                    }
                    if offered.is_empty() {
                        div { class: "fts-mb-empty", "No other file of this kind" }
                    }
                    for other in offered {
                        div {
                            class: "pick",
                            "data-media-replacement": "{other}",
                            onclick: {
                                let (items, replacing) = (items.clone(), replacing.clone());
                                let other = other.clone();
                                move |_| {
                                    tool.set(None);
                                    let actions = replace(&items, &replacing, &other);
                                    if !actions.is_empty() {
                                        execute.call(actions);
                                    }
                                }
                            },
                            "{other}"
                        }
                    }
                }
            }
            if now == Some(Tool::Rename) {
                div { class: "fts-mb-picker",
                    input {
                        class: "fts-mb-filter",
                        "data-media-rename": "",
                        value: "{draft}",
                        autofocus: true,
                        oninput: move |event| draft.set(event.value()),
                        onkeydown: move |event: KeyboardEvent| match event.key().to_string().as_str() {
                            "Enter" => {
                                tool.set(None);
                                if let Some(to) = renamed(&typed, &draft()) {
                                    on_rename.call((typed.id.clone(), to));
                                }
                            }
                            "Escape" => tool.set(None),
                            _ => {}
                        },
                    }
                    span { class: "hint", "Enter renames the file on disk; its items follow" }
                }
            }
            div { class: "fts-mb-bar",
                span { class: "which", "{row.name}" }
                if row.used() {
                    span { class: "uses", "{uses}" }
                    button {
                        class: "act",
                        "data-media-select": "",
                        onclick: move |_| {
                            if let Some(action) = select_items(&selecting) {
                                execute.call(vec![action]);
                            }
                        },
                        "Select items"
                    }
                    if row.relinkable {
                        button {
                            class: if now == Some(Tool::Replace) { "act lit" } else { "act" },
                            "data-media-replace": "",
                            onclick: move |_| {
                                search.set(String::new());
                                tool.set(if tool() == Some(Tool::Replace) { None } else { Some(Tool::Replace) });
                            },
                            "Replace…"
                        }
                    }
                }
                button {
                    class: if now == Some(Tool::Rename) { "act lit" } else { "act" },
                    "data-media-rename-start": "",
                    onclick: move |_| {
                        draft.set(renaming.name.clone());
                        tool.set(if tool() == Some(Tool::Rename) { None } else { Some(Tool::Rename) });
                    },
                    "Rename…"
                }
                if row.used() {
                    button {
                        class: if now == Some(Tool::Remove) { "act danger armed" } else { "act danger" },
                        "data-media-remove": "",
                        onclick: move |_| {
                            if tool() == Some(Tool::Remove) {
                                tool.set(None);
                                execute.call(remove_from_project(&removing));
                            } else {
                                tool.set(Some(Tool::Remove));
                            }
                        },
                        if now == Some(Tool::Remove) { "Remove {row.items.len()} items?" } else { "Remove from project" }
                    }
                } else {
                    button {
                        class: if now == Some(Tool::Delete) { "act danger armed" } else { "act danger" },
                        "data-media-delete": "",
                        onclick: move |_| {
                            if tool() == Some(Tool::Delete) {
                                tool.set(None);
                                on_delete.call(vec![deleting.clone()]);
                            } else {
                                tool.set(Some(Tool::Delete));
                            }
                        },
                        if now == Some(Tool::Delete) { "Move to “{media::ASIDE}”?" } else { "Put aside…" }
                    }
                }
            }
        }
    }
}
