//! The FX Bay (REAPER's Project Bay, FX tab): every effect in the project,
//! on tracks, their inputs, items and the master, grouped by plug-in. Each
//! row says where the effect is (track and slot), its plug-in's kind
//! (built-in, VST3, CLAP, AU…) and whether it's bypassed or offline.
//!
//! A row's switch bypasses it or turns it on; a group's switches every
//! instance at once, removes them, or puts another installed plug-in in
//! their place (the chain's rule: each keeps its slot, bypass and wet).
//! Pressing a row picks its track, so its chain is the one shown. Every
//! gesture is one `execute`, worked out first as plain values ([`model`]).

mod model;
#[cfg(test)]
mod tests;

pub use model::{FxRow, Group, Kind, bypass, css_colour, filtered, focus, groups, remove, replace, replacements, rows};

use actions::Action;
use dioxus::prelude::*;
use plugin_host::Descriptor;
use project::ProjectState;
use track::TrackId;
use window_parts::{Button, Choices, Close, Field, Item, Tick, Tone};

const STYLE: &str = include_str!("fx_bay.css");

/// The bay over `project`'s effects, offering `installed` plug-ins as
/// replacements. Every gesture sends its actions to `execute`, one call
/// each; a row pressed is also told to `on_open` (its track), for the
/// window to show that track's chain.
#[component]
pub fn FxBay(
    project: ProjectState,
    installed: Vec<Descriptor>,
    execute: EventHandler<Vec<Action>>,
    on_open: EventHandler<TrackId>,
) -> Element {
    let mut text = use_signal(String::new);
    let mut kind = use_signal(|| Option::<Kind>::None);
    let replacing = use_signal(|| Option::<String>::None);
    let removing = use_signal(|| Option::<String>::None);
    let all = rows(&project);
    let shown = filtered(&all, &text.read(), kind());
    let groups = groups(&shown);
    // Every kind there is one of, after all of them.
    let offered: Vec<Option<Kind>> = std::iter::once(None)
        .chain(
            Kind::ALL
                .into_iter()
                .filter(|kind| all.iter().any(|row| row.kind == *kind))
                .map(Some),
        )
        .collect();
    let count = if shown.len() == all.len() {
        format!("{} effects · {} plug-ins", all.len(), groups.len())
    } else {
        format!("{} of {} effects", shown.len(), all.len())
    };

    rsx! {
        style { {STYLE} }
        div { class: "fts-fx", "data-fx-bay": "",
            div { class: "fts-fx-head",
                Field {
                    value: text(),
                    placeholder: "Filter by name or track",
                    oninput: move |typed| text.set(typed),
                    "data-fx-filter": "",
                    style: "flex:0 1 240px;",
                }
                Choices {
                    names: offered.iter().map(|each| each.map_or("All", Kind::label).to_owned()).collect::<Vec<_>>(),
                    lit: offered.iter().position(|each| *each == kind()).into_iter().collect::<Vec<_>>(),
                    mark: "fx-kind",
                    onpick: move |n: usize| kind.set(offered.get(n).copied().flatten()),
                }
                span { class: "fts-fx-count", "{count}" }
            }
            div { class: "fts-fx-columns",
                span { class: "c-place", "Where" }
                span { class: "c-slot", "Slot" }
                span { class: "c-name", "Name" }
                span { class: "c-state", "State" }
                span { class: "c-act" }
            }
            div { class: "fts-fx-list",
                if groups.is_empty() {
                    div { class: "fts-fx-empty", if all.is_empty() { "No effects in this session" } else { "No effect matches" } }
                }
                for group in groups {
                    GroupRows {
                        key: "{group.processor}",
                        group: group.clone(),
                        installed: installed.clone(),
                        replacing,
                        removing,
                        execute,
                        on_open,
                    }
                }
            }
        }
    }
}

/// One plug-in's heading, its replacement picker when open, and its rows.
#[component]
fn GroupRows(
    group: Group,
    installed: Vec<Descriptor>,
    replacing: Signal<Option<String>>,
    removing: Signal<Option<String>>,
    execute: EventHandler<Vec<Action>>,
    on_open: EventHandler<TrackId>,
) -> Element {
    let mut search = use_signal(String::new);
    let processor = group.processor.clone();
    let picking = replacing() == Some(processor.clone());
    let confirming = removing() == Some(processor.clone());
    let all_off = group.all_bypassed();
    let instances = if group.rows.len() == 1 {
        "1 instance".to_owned()
    } else {
        format!("{} instances", group.rows.len())
    };
    let offered = if picking {
        replacements(&installed, &search.read())
    } else {
        Vec::new()
    };
    let rows = group.rows.clone();
    let (for_bypass, for_remove, for_replace) = (rows.clone(), rows.clone(), rows.clone());
    let (pick_key, remove_key) = (processor.clone(), processor.clone());

    rsx! {
        div { class: "fts-fx-group", "data-fx-group": "{group.processor}",
            span { class: "plugin", "{group.plugin}" }
            span { class: "badge", "{group.kind.label()}" }
            span { class: "instances", "{instances}" }
            span { class: "spacer" }
            Button {
                bar: true,
                "data-fx-group-bypass": "",
                onpress: move |()| {
                    let actions = bypass(&for_bypass, !all_off);
                    if !actions.is_empty() {
                        execute.call(actions);
                    }
                },
                if all_off { "Enable all" } else { "Bypass all" }
            }
            Button {
                bar: true,
                tone: if picking { Tone::Main } else { Tone::Plain },
                "data-fx-group-replace": "",
                onpress: move |()| {
                    let open = replacing() != Some(pick_key.clone());
                    replacing.set(open.then(|| pick_key.clone()));
                    search.set(String::new());
                },
                "Replace…"
            }
            Button {
                bar: true,
                tone: if confirming { Tone::Danger } else { Tone::Plain },
                "data-fx-group-remove": "",
                onpress: move |()| {
                    if removing() == Some(remove_key.clone()) {
                        removing.set(None);
                        execute.call(remove(&for_remove));
                    } else {
                        removing.set(Some(remove_key.clone()));
                    }
                },
                if confirming { "Remove {group.rows.len()}?" } else { "Remove all" }
            }
        }
        if picking {
            div {
                class: "fts-fx-picker",
                "data-fx-picker": "",
                // Escape puts the picker away, not the bay.
                onkeydown: move |event: KeyboardEvent| if event.key().to_string() == "Escape" {
                    event.stop_propagation();
                    replacing.set(None);
                },
                Field {
                    value: search(),
                    placeholder: "Replace with…",
                    first: true,
                    oninput: move |typed| search.set(typed),
                    style: "flex:none; width:260px;",
                }
                if offered.is_empty() {
                    div { class: "fts-fx-empty", if installed.is_empty() { "No plug-ins found on this computer" } else { "No plug-in matches" } }
                }
                for plugin in offered {
                    Item {
                        key: "{plugin.id}",
                        "data-fx-replacement": "{plugin.id}",
                        onpress: {
                            let rows = for_replace.clone();
                            let plugin = plugin.clone();
                            move |()| {
                                replacing.set(None);
                                let actions = replace(&rows, &plugin);
                                if !actions.is_empty() {
                                    execute.call(actions);
                                }
                            }
                        },
                        span { class: "fts-w-item-name", "{plugin.name}" }
                        span { class: "fts-w-note", "{plugin.vendor}" }
                        span { class: "badge", "{plugin.id.format.prefix()}" }
                    }
                }
            }
        }
        for row in rows {
            RowLine { key: "{row.block}", row: row.clone(), execute, on_open }
        }
    }
}

/// One effect's row.
#[component]
fn RowLine(row: FxRow, execute: EventHandler<Vec<Action>>, on_open: EventHandler<TrackId>) -> Element {
    let swatch = row.colour.map_or_else(|| "transparent".to_owned(), css_colour);
    let slot = if row.layer == signal::MAIN {
        format!("{}", row.slot)
    } else {
        format!("{} · {}", row.layer, row.slot)
    };
    let state = if row.offline {
        "Offline"
    } else if row.bypassed {
        "Bypassed"
    } else {
        "On"
    };
    let (pressed, switched, removed) = (row.clone(), row.clone(), row.clone());
    rsx! {
        div {
            class: if row.bypassed || row.offline { "fts-fx-row off" } else { "fts-fx-row" },
            "data-fx-row": "{row.block}",
            onclick: move |_| {
                if let Some(action) = focus(&pressed) {
                    execute.call(vec![action]);
                }
                if let Some(track) = pressed.track {
                    on_open.call(track);
                }
            },
            span { class: "c-place",
                span { class: "swatch", style: "background:{swatch};" }
                span { class: "text", "{row.place}" }
            }
            span { class: "c-slot", "{slot}" }
            span { class: "c-name", "{row.name}" }
            // A press on either isn't one on the row.
            span { class: "c-state", onclick: move |event| event.stop_propagation(),
                Tick {
                    on: !row.bypassed && !row.offline,
                    label: state,
                    "data-fx-bypass": "{row.block}",
                    title: if row.bypassed { "Turn on" } else { "Bypass" },
                    ontick: move |_| execute.call(bypass(std::slice::from_ref(&switched), !switched.bypassed)),
                }
            }
            span { class: "c-act", "data-fx-remove": "{row.block}", onclick: move |event| event.stop_propagation(),
                Close { bar: true, title: "Remove this effect", onpress: move |()| execute.call(remove(std::slice::from_ref(&removed))) }
            }
        }
    }
}
