//! Home: the rigs there are, those opened last first, found by name, each a
//! press from open; copied, renamed and deleted from its menu; and the
//! templates a new one starts from.

use app_frame::look::{Accent, DIM, INK, RAISED, RED, RIM};
use dioxus::prelude::*;
use signal_performance::Template;

use crate::host::{HostRef, RigCard};
use crate::open_rigs::OpenRigs;
use crate::window::{Answer, GROUNDS, use_answers};

const ACCENT: Accent = Accent::SIGNAL;
/// What a finger presses, points.
const TOUCH: u32 = 44;
/// How many rigs the Recent row holds.
const RECENT: usize = 4;

/// Whether rig `name` answers `query`: every word of it, any case.
fn finds(name: &str, query: &str) -> bool {
    let name = name.to_lowercase();
    query.to_lowercase().split_whitespace().all(|word| name.contains(word))
}

/// `one` or `many`, counted.
fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// What a tile says of its rig.
fn line(card: &RigCard) -> String {
    if card.stacks.is_empty() {
        return String::new();
    }
    let patches = card.stacks.iter().map(|(_, patches)| patches).sum();
    format!(
        "{} · {}",
        counted(card.stacks.len(), "stack", "stacks"),
        counted(patches, "patch", "patches")
    )
}

/// The rigs under Recent (none while something is searched for, or while
/// they'd only be the list again), and all of them by name.
fn listed(cards: &[RigCard], query: &str) -> (Vec<RigCard>, Vec<RigCard>) {
    let mut all: Vec<RigCard> = cards.iter().filter(|card| finds(&card.name, query)).cloned().collect();
    let recent = if query.trim().is_empty() && cards.len() > RECENT {
        all.iter().filter(|card| card.opened.is_some()).take(RECENT).cloned().collect()
    } else {
        Vec::new()
    };
    all.sort_by_key(|card| card.name.to_lowercase());
    (recent, all)
}

/// What a tile's menu does.
#[derive(Clone, Copy, PartialEq)]
enum Does {
    Duplicate,
    Rename,
    Delete,
}

const MENU: [(Does, &str); 3] = [(Does::Duplicate, "Duplicate"), (Does::Rename, "Rename"), (Does::Delete, "Delete")];

/// What Home says at its foot: a rig deleted, to undo, or why something
/// wasn't done.
#[derive(Clone, PartialEq)]
enum Said {
    Deleted { name: String, bin: String },
    Refused(String),
}

/// What has the keyboard.
#[derive(Clone, PartialEq)]
enum On {
    Search,
    Tile(String),
}

/// The tiles' shared state.
#[derive(Clone, Copy, PartialEq)]
struct Tiles {
    /// The tile whose menu is down.
    menu: Signal<Option<String>>,
    /// The tile being renamed.
    renaming: Signal<Option<String>>,
    keyboard: Signal<Option<On>>,
    open: Callback<String>,
    act: Callback<(Does, String)>,
    rename: Callback<(String, String)>,
}

/// The rigs, those open marked; `onopen` with the one pressed, `onnew` with
/// the template to start from.
#[component]
pub(crate) fn Home(host: HostRef, open: ReadSignal<OpenRigs>, onopen: Callback<String>, onnew: Callback<Template>) -> Element {
    let mut query = use_signal(String::new);
    let mut cards = use_signal(|| host.0.library());
    let mut said = use_signal(|| None::<Said>);
    let mut menu = use_signal(|| None::<String>);
    let mut renaming = use_signal(|| None::<String>);
    let act = use_callback({
        let host = host.clone();
        move |(does, name): (Does, String)| {
            menu.set(None);
            said.set(None);
            match does {
                Does::Rename => renaming.set(Some(name)),
                Does::Duplicate => match host.0.duplicate_rig(&name) {
                    // Its name is the next thing wanted of a copy.
                    Ok(copy) => renaming.set(Some(copy)),
                    Err(why) => said.set(Some(Said::Refused(why))),
                },
                Does::Delete => match host.0.delete_rig(&name) {
                    Ok(bin) => said.set(Some(Said::Deleted { name, bin })),
                    Err(why) => said.set(Some(Said::Refused(why))),
                },
            }
            cards.set(host.0.library());
        }
    });
    let rename = use_callback({
        let host = host.clone();
        move |(name, to): (String, String)| {
            renaming.set(None);
            if to.trim() == name || to.trim().is_empty() {
                return;
            }
            said.set(host.0.rename_rig(&name, &to).err().map(Said::Refused));
            cards.set(host.0.library());
        }
    });
    let mut keyboard = use_signal(|| None::<On>);
    let tiles = Tiles {
        menu,
        renaming,
        keyboard,
        open: onopen,
        act,
        rename,
    };
    let (recent, all) = listed(&cards.read(), &query.read());
    let first = all.first().map(|card| card.name.clone());
    use_answers(use_callback({
        let first = first.clone();
        move |answer| match (answer, keyboard()) {
            (Answer::Escape, _) if menu.peek().is_some() => menu.set(None),
            (Answer::Escape, Some(On::Search)) => query.set(String::new()),
            (Answer::Enter, Some(On::Search)) => {
                if let Some(first) = first.clone() {
                    onopen.call(first);
                }
            }
            (Answer::Rename, Some(On::Tile(name))) => act.call((Does::Rename, name)),
            (Answer::Delete, Some(On::Tile(name))) => act.call((Does::Delete, name)),
            _ => {}
        }
    }));
    let empty = if cards.read().is_empty() {
        "No rigs yet".to_owned()
    } else {
        format!("No rig is called “{}”", query.read().trim())
    };
    let none = all.is_empty();
    let searching = !query.read().trim().is_empty();
    rsx! {
        div {
            "data-signal-home": "",
            style: "position:absolute; inset:0; background:{GROUNDS.panel}; color:{INK};",
            div { style: "position:absolute; inset:0; overflow-y:auto; box-sizing:border-box; padding:28px 24px 96px;",
                onclick: move |_| menu.set(None),
                div { style: "max-width:1080px; margin:0 auto; display:flex; flex-direction:column; gap:28px;",
                    div { style: "display:flex; flex-wrap:wrap; align-items:center; gap:12px;",
                        span { style: "flex:1 1 120px; font-size:26px; font-weight:750;", "Rigs" }
                        input {
                            "data-rig-search": "",
                            r#type: "search",
                            aria_label: "Find a rig",
                            placeholder: "Find a rig",
                            autocomplete: "off",
                            value: "{query}",
                            // 16 px, or Safari zooms the page to the field.
                            style: "flex:0 1 280px; min-width:0; height:{TOUCH}px; box-sizing:border-box; padding:0 14px; border-radius:10px; border:1px solid {RIM}; background:{GROUNDS.seam}; color:inherit; font-size:16px; outline:none;",
                            oninput: move |event| query.set(event.value()),
                            onfocus: move |_| keyboard.set(Some(On::Search)),
                            onblur: move |_| keyboard.set(None),
                        }
                        button {
                            "data-home-new": "",
                            style: "flex:none; height:{TOUCH}px; padding:0 20px; border:none; border-radius:10px; background:{ACCENT.fill}; color:{ACCENT.on_fill}; font-size:15px; font-weight:650; cursor:pointer;",
                            onclick: move |_| onnew.call(Template::Guitar),
                            "New rig"
                        }
                    }
                    if none {
                        div { "data-home-empty": "", style: "padding:48px 0; text-align:center; font-size:15px; color:{DIM};", "{empty}" }
                    }
                    if !recent.is_empty() {
                        Row { name: "Recent", cards: recent, open, tiles }
                    }
                    if !none {
                        Row { name: "All rigs", cards: all, open, tiles }
                    }
                    if !searching {
                        div { style: "display:flex; flex-direction:column; gap:10px;",
                            Heading { name: "Templates" }
                            div { style: "display:flex; flex-wrap:wrap; gap:12px;",
                                for template in Template::ALL {
                                    button {
                                        key: "{template.name()}",
                                        "data-home-template": "{template.name()}",
                                        style: "flex:0 1 240px; min-width:0; height:56px; box-sizing:border-box; padding:0 16px; display:flex; align-items:center; border-radius:12px; border:1px dashed #3b3e46; background:transparent; color:{INK}; font-size:15px; font-weight:600; cursor:pointer;",
                                        onclick: move |_| onnew.call(template),
                                        "{template.name()}"
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let Some(now) = said() {
                div { style: "position:absolute; left:0; right:0; bottom:24px; display:flex; justify-content:center;",
                    div { "data-home-said": "", role: "status", style: "display:flex; align-items:center; gap:14px; min-height:{TOUCH}px; padding:0 8px 0 18px; border-radius:12px; border:1px solid {RIM}; background:{RAISED}; font-size:14px;",
                        match now {
                            Said::Deleted { name, bin } => {
                                let host = host.clone();
                                rsx! {
                                    span { "{name} deleted" }
                                    button {
                                        "data-home-undo": "",
                                        style: "height:36px; padding:0 14px; border:none; border-radius:8px; background:transparent; color:{ACCENT.ink}; font-size:14px; font-weight:700; cursor:pointer;",
                                        onclick: move |_| {
                                            said.set(host.0.undelete_rig(&bin).err().map(Said::Refused));
                                            cards.set(host.0.library());
                                        },
                                        "Undo"
                                    }
                                }
                            }
                            Said::Refused(why) => rsx! { span { style: "color:{RED}; padding-right:10px;", "{why}" } },
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Heading(name: &'static str) -> Element {
    rsx! { span { style: "font-size:13px; font-weight:650; color:{DIM};", "{name}" } }
}

#[component]
fn Row(name: &'static str, cards: Vec<RigCard>, open: ReadSignal<OpenRigs>, tiles: Tiles) -> Element {
    rsx! {
        div { "data-home-row": "{name}", style: "display:flex; flex-direction:column; gap:10px;",
            Heading { name }
            div { style: "display:flex; flex-wrap:wrap; gap:12px;",
                for card in cards {
                    Tile { key: "{card.name}", row: name, card, open, tiles }
                }
            }
        }
    }
}

/// One rig: open when pressed; its menu from the dots or a right click.
#[component]
fn Tile(row: &'static str, card: RigCard, open: ReadSignal<OpenRigs>, tiles: Tiles) -> Element {
    let Tiles {
        mut menu,
        mut renaming,
        mut keyboard,
        open: onopen,
        act,
        rename,
    } = tiles;
    let name = card.name.clone();
    // A rig is in two rows: its menu is one tile's.
    let id = format!("{row}/{name}");
    let state = {
        let rigs = open.read();
        let there = rigs.rigs().iter().find(|rig| rig.name == name);
        there.map(|rig| (rigs.active() == Some(rig.id), rig.unsaved))
    };
    let (rim, say) = match state {
        Some((true, _)) => (ACCENT.ink, "Playing"),
        Some((false, _)) => (DIM, "Open"),
        None => (RIM, ""),
    };
    let unsaved = state.is_some_and(|(_, unsaved)| unsaved);
    let line = line(&card);
    let down = menu.read().as_ref() == Some(&id);
    let named = renaming.read().as_ref() == Some(&name) && row != "Recent";
    let lift = if down { 5 } else { 0 };
    rsx! {
        div { style: "position:relative; z-index:{lift}; flex:0 1 260px; min-width:220px; height:92px;",
            if named {
                RenameField { name: name.clone(), rename, onleave: move |()| renaming.set(None) }
            } else {
                button {
                    "data-signal-rig-choice": "{name}",
                    style: "position:absolute; inset:0; box-sizing:border-box; padding:14px 48px 14px 16px; display:flex; flex-direction:column; justify-content:space-between; align-items:flex-start; border-radius:12px; border:1px solid {rim}; background:{RAISED}; color:{INK}; text-align:left; cursor:pointer;",
                    onclick: {
                        let name = name.clone();
                        move |_| onopen.call(name.clone())
                    },
                    oncontextmenu: {
                        let id = id.clone();
                        move |event: MouseEvent| {
                            event.prevent_default();
                            menu.set(Some(id.clone()));
                        }
                    },
                    onfocus: {
                        let name = name.clone();
                        move |_| keyboard.set(Some(On::Tile(name.clone())))
                    },
                    onblur: move |_| keyboard.set(None),
                    span { style: "max-width:100%; font-size:17px; font-weight:650; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{name}" }
                    span { style: "max-width:100%; display:flex; align-items:center; gap:8px; font-size:12px; color:{DIM}; white-space:nowrap;",
                        if !say.is_empty() {
                            span { style: "font-weight:700; color:{rim};", "{say}" }
                        }
                        if unsaved {
                            span { title: "Not saved", style: "width:6px; height:6px; border-radius:3px; background:{INK};" }
                        }
                        span { "{line}" }
                    }
                }
                button {
                    "data-rig-menu": "{name}",
                    aria_label: "More for {name}",
                    aria_expanded: "{down}",
                    style: "position:absolute; top:4px; right:4px; width:{TOUCH}px; height:{TOUCH}px; display:flex; align-items:center; justify-content:center; border:none; border-radius:10px; background:transparent; cursor:pointer;",
                    onclick: move |event| {
                        event.stop_propagation();
                        let next = (!down).then(|| id.clone());
                        menu.set(next);
                    },
                    svg { width: "18", height: "18", view_box: "0 0 18 18",
                        for x in [4, 9, 14] {
                            circle { cx: "{x}", cy: "9", r: "1.6", fill: DIM }
                        }
                    }
                }
            }
            if down {
                div { "data-rig-menu-open": "", role: "menu", style: "position:absolute; top:46px; right:4px; z-index:6; width:180px; padding:6px; box-sizing:border-box; border-radius:12px; border:1px solid {RIM}; background:{GROUNDS.bar}; box-shadow:0 12px 32px rgba(0,0,0,0.5);",
                    for (does, words) in MENU {
                        {
                            let name = name.clone();
                            let ink = if does == Does::Delete { RED } else { INK };
                            rsx! {
                                button {
                                    key: "{words}",
                                    role: "menuitem",
                                    "data-rig-does": "{words}",
                                    style: "width:100%; height:{TOUCH}px; padding:0 12px; display:flex; align-items:center; border:none; border-radius:8px; background:transparent; color:{ink}; font-size:15px; font-weight:550; cursor:pointer;",
                                    onclick: move |event| {
                                        event.stop_propagation();
                                        act.call((does, name.clone()));
                                    },
                                    "{words}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A tile's name being typed: Enter or a press elsewhere keeps it, Escape
/// doesn't.
#[component]
fn RenameField(name: String, rename: Callback<(String, String)>, onleave: EventHandler<()>) -> Element {
    let mut typed = use_signal(|| name.clone());
    let mut done = use_signal(|| false);
    let was = name.clone();
    let keep = move || {
        if !done() {
            done.set(true);
            rename.call((was.clone(), typed()));
        }
    };
    let mut left = keep.clone();
    let mut entered = keep.clone();
    use_answers(use_callback(move |answer| match answer {
        Answer::Enter => entered(),
        Answer::Escape => {
            done.set(true);
            onleave.call(());
        }
        _ => {}
    }));
    rsx! {
        signal_live_view::KeysBack {}
        input {
            "data-rig-rename": "{name}",
            r#type: "text",
            aria_label: "Name",
            autocomplete: "off",
            value: "{typed}",
            style: "position:absolute; inset:0; width:100%; height:100%; box-sizing:border-box; padding:0 16px; border-radius:12px; border:1px solid {ACCENT.ink}; background:{GROUNDS.seam}; color:{INK}; font-size:17px; font-weight:650; outline:none;",
            onclick: move |event| event.stop_propagation(),
            onmounted: move |event: MountedEvent| async move {
                let _ = event.set_focus(true).await;
            },
            oninput: move |event| typed.set(event.value()),
            onblur: move |_| left(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(name: &str, opened: Option<u64>) -> RigCard {
        RigCard {
            name: name.into(),
            stacks: vec![("Main".into(), 3), ("Leads".into(), 1)],
            opened,
        }
    }

    #[test]
    fn a_rig_is_found_by_any_words_of_its_name() {
        assert!(finds("Worship Guitar", "guit wor"));
        assert!(finds("Worship Guitar", " "));
        assert!(!finds("Worship Guitar", "bass"));
    }

    #[test]
    fn a_tile_counts_its_stacks_and_patches() {
        assert_eq!(line(&card("One", None)), "2 stacks · 4 patches");
        assert_eq!(
            line(&RigCard {
                stacks: vec![("Main".into(), 1)],
                ..card("One", None)
            }),
            "1 stack · 1 patch"
        );
        assert_eq!(
            line(&RigCard {
                stacks: vec![],
                ..card("One", None)
            }),
            "",
            "one that doesn't read says nothing"
        );
    }

    #[test]
    fn recent_is_the_last_opened_and_only_when_there_are_more() {
        let few = [card("B", Some(2)), card("A", None)];
        let (recent, all) = listed(&few, "");
        assert!(recent.is_empty());
        assert_eq!(all.iter().map(|card| card.name.as_str()).collect::<Vec<_>>(), ["A", "B"]);
        let many = [
            card("E", Some(9)),
            card("D", Some(5)),
            card("A", None),
            card("B", None),
            card("C", None),
        ];
        assert_eq!(
            listed(&many, "").0.iter().map(|card| card.name.as_str()).collect::<Vec<_>>(),
            ["E", "D"]
        );
        assert!(listed(&many, "a").0.is_empty(), "a search has one list");
    }
}
