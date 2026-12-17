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
    let kinds: Vec<Kind> = Kind::ALL
        .into_iter()
        .filter(|kind| all.iter().any(|row| row.kind == *kind))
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
                span { class: "fts-fx-title", "FX Bay" }
                input {
                    class: "fts-fx-filter",
                    "data-fx-filter": "",
                    placeholder: "Filter by name or track",
                    value: "{text}",
                    oninput: move |event| text.set(event.value()),
                }
                div { class: "fts-fx-kinds",
                    button {
                        class: if kind().is_none() { "chip lit" } else { "chip" },
                        "data-fx-kind": "all",
                        onclick: move |_| kind.set(None),
                        "All"
                    }
                    for each in kinds {
                        button {
                            class: if kind() == Some(each) { "chip lit" } else { "chip" },
                            "data-fx-kind": "{each.label()}",
                            onclick: move |_| kind.set(if kind() == Some(each) { None } else { Some(each) }),
                            "{each.label()}"
                        }
                    }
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
            button {
                class: "act",
                "data-fx-group-bypass": "",
                onclick: move |_| {
                    let actions = bypass(&for_bypass, !all_off);
                    if !actions.is_empty() {
                        execute.call(actions);
                    }
                },
                if all_off { "Enable all" } else { "Bypass all" }
            }
            button {
                class: if picking { "act lit" } else { "act" },
                "data-fx-group-replace": "",
                onclick: move |_| {
                    let open = replacing() != Some(pick_key.clone());
                    replacing.set(open.then(|| pick_key.clone()));
                    search.set(String::new());
                },
                "Replace…"
            }
            button {
                class: if confirming { "act danger armed" } else { "act danger" },
                "data-fx-group-remove": "",
                onclick: move |_| {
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
            div { class: "fts-fx-picker", "data-fx-picker": "",
                input {
                    class: "fts-fx-filter",
                    placeholder: "Replace with…",
                    value: "{search}",
                    autofocus: true,
                    oninput: move |event| search.set(event.value()),
                }
                if offered.is_empty() {
                    div { class: "fts-fx-empty", if installed.is_empty() { "No plug-ins found on this computer" } else { "No plug-in matches" } }
                }
                for plugin in offered {
                    div {
                        class: "pick",
                        "data-fx-replacement": "{plugin.id}",
                        onclick: {
                            let rows = for_replace.clone();
                            let plugin = plugin.clone();
                            move |_| {
                                replacing.set(None);
                                let actions = replace(&rows, &plugin);
                                if !actions.is_empty() {
                                    execute.call(actions);
                                }
                            }
                        },
                        span { class: "name", "{plugin.name}" }
                        span { class: "vendor", "{plugin.vendor}" }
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
            span { class: "c-state",
                button {
                    class: if row.bypassed { "power" } else { "power on" },
                    "data-fx-bypass": "{row.block}",
                    title: if row.bypassed { "Turn on" } else { "Bypass" },
                    onclick: move |event| {
                        event.stop_propagation();
                        execute.call(bypass(std::slice::from_ref(&switched), !switched.bypassed));
                    },
                }
                span { class: "said", "{state}" }
            }
            span { class: "c-act",
                button {
                    class: "remove",
                    "data-fx-remove": "{row.block}",
                    title: "Remove this effect",
                    onclick: move |event| {
                        event.stop_propagation();
                        execute.call(remove(std::slice::from_ref(&removed)));
                    },
                    "×"
                }
            }
        }
    }
}
