//! The browser drawn: its header (what it follows, and the link to the
//! selection), the search and its chips, the sources down the left, and
//! the place it's at under a path bar (Logic's narrow browser: one list,
//! walked into and back up).
//!
//! | gesture | does |
//! |---|---|
//! | press a row that holds things | opens it |
//! | press any other row, or a plug-in | picks it, and auditions it |
//! | double press · Enter | loads the picked row where the browser points |
//! | a row's + (a plug-in) | loads it |
//! | a plug-in's, a preset's or a file's row dragged out | puts it where it's let go |
//! | a row's arrow | opens it |
//! | a footer button | the library's act on the place, or on the row picked |
//! | a path bar step | back up to it |
//! | a chip | that tag on or off |
//! | Up · Down | picks the row before or after, and auditions it |
//! | Right · Left | opens the picked row; back up a step |
//! | Esc | ends what is heard, and leaves the slot or gap it was opened for; in the search, clears it too |
//!
//! Narrow, its sources are a rail of icons. Under a finger (`touch`) they're
//! one choice by name beside the search, a step in has one row back, and a tap
//! loads a row where the library says so ([`Library::tap_loads`]).

use dioxus::prelude::*;

use crate::model::{Act, Focus, Item, Kind, Libraries, Order, Place, Query, Source, found, stepped, tags_of};

/// What the selection asks the browser to show, in context: an inspector
/// sets it as its slot or module is picked (Logic's Browser Focus).
#[derive(Clone, Copy)]
pub struct BrowseFocus(pub Signal<Option<Focus>>);

/// The pick moved from outside it (a key, a footer's arrows), in context: how
/// many rows in all since it was made, each step heard.
#[derive(Clone, Copy)]
pub struct BrowseStep(pub Signal<i32>);

/// How the browser is set, in context where the app keeps it while the
/// browser is shut.
#[derive(Clone, Copy)]
pub struct BrowseSet(pub Signal<Setting>);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Setting {
    pub order: Order,
    /// A row pressed is heard.
    pub hears: bool,
}

impl Default for Setting {
    fn default() -> Setting {
        Setting {
            order: Order::Listed,
            hears: true,
        }
    }
}

/// Narrower than this its sources are a rail of icons, px.
const NARROW: f64 = 250.0;

/// How many search results a list shows at most.
const MOST: usize = 300;
/// How many chips search offers.
const CHIPS: usize = 8;

const GROUND: &str = "#18191c";
const SIDE: &str = "#1d1e22";
const RULE: &str = "#2a2c31";
const TEXT: &str = "#e5e7eb";
const DIM: &str = "#8b9099";
const LIT: &str = "#2f6fea";
const RAISED: &str = "#26282d";
/// A finger's: a field's ground, a row that's picked, and what a button that
/// matters is.
const GLASS: &str = "#ffffff14";
const BRIGHT: &str = "#f5f6f8";

/// The browser: the app's [`Libraries`] in context draw what's in it.
/// `revision`: a number the app moves on when what's in its library
/// changed (an edit, another track selected), so it's drawn again.
/// `follows`: what it follows is on screen beside it; its link is drawn only
/// then. `touch`: under a finger, its rows as tall as one needs.
#[component]
pub fn Browser(#[props(default)] revision: u64, #[props(default = true)] follows: bool, #[props(default)] touch: bool) -> Element {
    let _ = revision;
    let Some(library) = try_use_context::<Libraries>() else {
        return rsx! { div { style: "padding:12px; color:{DIM};", "Nothing to browse here" } };
    };
    let focus = try_use_context::<BrowseFocus>();
    let sources = library.0.sources();
    let first = sources.first().map(|source| Place::at(&source.id)).unwrap_or_default();
    let mut place = use_signal(|| focus.and_then(|focus| focus.0.peek().clone()).map_or(first, |focus| focus.place));
    let mut query = use_signal(Query::default);
    let mut linked = use_signal(|| true);
    let mut files = use_signal(Vec::<(Vec<String>, Item)>::new);
    let mut picked = use_signal(|| None::<(Vec<String>, String)>);
    let mut across = use_signal(|| None::<f64>);
    let own = use_signal(Setting::default);
    let mut setting = try_use_context::<BrowseSet>().map_or(own, |kept| kept.0);
    let Setting { order, hears } = setting();
    // The chips asked for with nothing searched.
    let mut filtering = use_signal(|| false);
    // Under a finger: the sources listed, to choose one.
    let mut choosing = use_signal(|| false);
    // An act asking for a name, and the name so far.
    let mut asking = use_signal(|| None::<(Act, String)>);
    // Linked, it goes where the selection asks.
    use_effect(move || {
        let Some(focus) = focus else { return };
        if let Some(asked) = (focus.0)()
            && *linked.peek()
        {
            place.set(asked.place);
            query.set(Query::default());
            picked.set(None);
            files.write().clear();
            asking.set(None);
            choosing.set(false);
        }
    });
    // Shut, it's silent.
    use_drop({
        let library = library.clone();
        move || library.0.stop_audition()
    });
    let at = place();
    let asked = query();
    let here = library.0.items(&at.source, &at.path);
    let mut rows: Vec<(Vec<String>, Item)> = if asked.is_empty() {
        here.iter().cloned().map(|item| (at.path.clone(), item)).collect()
    } else {
        found(library.0.as_ref(), &at, &asked, MOST)
    };
    order.sort(&mut rows);
    // Only while something's searched for, or they're asked for: walking in
    // moves nothing down.
    let chips: Vec<String> = if asked.is_empty() && !filtering() {
        Vec::new()
    } else {
        tags_of(&rows.iter().map(|(_, item)| item.clone()).collect::<Vec<_>>())
            .into_iter()
            .filter(|tag| !asked.tags.iter().any(|on| on.eq_ignore_ascii_case(tag)))
            .take(CHIPS)
            .collect()
    };
    let steps = library.0.names(&at.source, &at.path);
    let adds_to = library.0.adds_to();
    let target = library.0.target();
    let rail = across().is_some_and(|across| across < NARROW);
    let tall = if touch { 44 } else { 24 };
    let (source_tall, source_wide) = if rail { (28, 34) } else { (24, 108) };
    let (act_tall, act_room) = if touch { (44, 12) } else { (20, 8) };
    let act_edge = if touch { "transparent" } else { RULE };
    let hears_ink = if hears { TEXT } else { DIM };
    // A finger's have no boxes.
    let (top_room, search_look, filter_look) = if touch {
        let ink = if filtering() { BRIGHT } else { DIM };
        (
            "0 6px 4px 16px",
            format!("height:44px; padding:0 16px; border-radius:22px; min-width:90px; border:0; background:{GLASS}; font-size:16px;"),
            format!("width:44px; height:44px; border:0; background:transparent; color:{ink};"),
        )
    } else {
        let ground = if filtering() { LIT } else { SIDE };
        (
            "8px 10px 4px",
            format!(
                "height:26px; padding:0 9px; border-radius:7px; min-width:0; border:1px solid {RULE}; background:{SIDE}; font-size:12px;"
            ),
            format!("width:26px; height:26px; border-radius:7px; border:1px solid {RULE}; background:{ground}; color:{TEXT};"),
        )
    };
    let filter_size = if touch { 18 } else { 13 };
    let letters = if touch { 16 } else { 12 };
    let (source_pad, source_sits, source_room) = if rail {
        ("2px", "center", "0")
    } else {
        ("4px", "flex-start", "0 6px")
    };
    let list_room = if touch { "0 0 8px" } else { "3px" };
    let source_name = sources
        .iter()
        .find(|source| source.id == at.source)
        .map_or_else(String::new, |source| source.name.clone());
    let label = focus
        .and_then(|focus| focus.0.peek().clone())
        .map(|focus| focus.label)
        .unwrap_or_default();
    let link_ground = if linked() { LIT } else { RAISED };
    let top_ink = if at.path.is_empty() { TEXT } else { DIM };
    let depth_now = at.path.len();
    let count = rows.len();
    // More than a list is looked through by hand: searched for.
    let left_out = count.saturating_sub(MOST);
    rows.truncate(MOST);
    // The row picked, if it's among these, and what can be done here.
    let picked_row = picked().and_then(|(path, id)| rows.iter().find(|(at_path, item)| *at_path == path && item.id == id).cloned());
    let picked_row_loads = picked_row.as_ref().is_some_and(|(_, item)| !item.press_opens());
    let picked_row_opens = picked_row.as_ref().is_some_and(|(_, item)| item.press_opens());
    let acts = library.0.acts(
        &at.source,
        picked_row.as_ref().map_or(at.path.as_slice(), |(path, _)| path.as_slice()),
        picked_row.as_ref().map(|(_, item)| item),
    );
    // Under a finger the footer is there only with something to press.
    let footed = !touch || asking.read().is_some() || picked_row_loads || !acts.is_empty();
    let count_said = if count == 1 {
        "1 item".to_owned()
    } else {
        format!("{count} items")
    };
    // The pick moved among what's drawn, and heard.
    let step = {
        let (library, rows, source) = (library.clone(), std::rc::Rc::new(rows.clone()), at.source.clone());
        move |by: i32, sounds: bool| {
            let now = picked
                .peek()
                .as_ref()
                .and_then(|(path, id)| rows.iter().position(|(at, item)| at == path && item.id == *id));
            let Some((path, item)) = stepped(&rows, now, by, sounds).filter(|to| Some(*to) != now).map(|to| &rows[to]) else {
                return;
            };
            files.write().clear();
            if item.kind.media() {
                files.write().push((path.clone(), item.clone()));
            }
            picked.set(Some((path.clone(), item.id.clone())));
            if hears {
                library.0.audition(&source, path, item);
            }
        }
    };
    let steps_asked = try_use_context::<BrowseStep>().map_or(0, |steps| (steps.0)());
    let mut steps_done = use_signal(|| steps_asked);
    if steps_asked != *steps_done.peek() {
        let by = steps_asked - *steps_done.peek();
        let mut step = step.clone();
        // After this is drawn: it's what's drawn that is stepped through.
        spawn(async move {
            let now = *steps_done.peek();
            if now != steps_asked {
                steps_done.set(steps_asked);
                step(by, true);
            }
        });
    }
    let opens = picked_row.clone().filter(|(_, item)| item.opens);
    let open_picked = move || {
        if let Some((path, item)) = &opens {
            let source = place.peek().source.clone();
            place.set(
                Place {
                    source,
                    path: path.clone(),
                }
                .inside(&item.id),
            );
            query.set(Query::default());
            picked.set(None);
            files.write().clear();
        }
    };
    let acting = library.clone();
    let do_act = move |act: Act, name: Option<String>| {
        let at = place.peek().clone();
        let chosen = picked.peek().clone().and_then(|(path, id)| {
            acting
                .0
                .items(&at.source, &path)
                .into_iter()
                .find(|item| item.id == id)
                .map(|item| (path, item))
        });
        match &chosen {
            Some((path, item)) => acting.0.act(&at.source, path, Some(item), &act.id, name),
            None => acting.0.act(&at.source, &at.path, None, &act.id, name),
        }
    };
    let loading = library.clone();
    let choose = {
        let library = library.clone();
        move |id: &str| {
            library.0.stop_audition();
            place.set(Place::at(id));
            query.set(Query::default());
            picked.set(None);
            files.write().clear();
            choosing.set(false);
        }
    };
    let load_picked = move |separate| {
        if !files.peek().is_empty() {
            loading.0.load_files(&place.peek().source, &files.peek(), separate);
            return;
        }
        // The one lit: not one picked before a search that leaves it out.
        if let Some((path, item)) = &picked_row {
            let source = place.peek().source.clone();
            loading.0.load(&source, path, item);
        }
    };
    rsx! {
        document::Style { ".fts-browse-row:hover {{ background: #24262b; }} .fts-browse-source:hover {{ background: #24262b; }} .fts-browse-chip:hover {{ border-color: #6b7079; }}" }
        div {
            "data-browser": "",
            tabindex: "0",
            style: "position:relative; width:100%; height:100%; display:flex; flex-direction:column; background:{GROUND}; color:{TEXT}; font-size:{letters}px; outline:none; min-width:0; min-height:0;",
            onmouseup: {
                let library = library.clone();
                move |_| library.0.let_go_row()
            },
            onresize: move |event| {
                let now = event.get_border_box_size().ok().map(|size| size.width).filter(|width| *width > 1.0);
                if now.is_some() && *across.peek() != now {
                    across.set(now);
                }
            },
            onkeydown: {
                let library = library.clone();
                let mut step = step.clone();
                let mut open_picked = open_picked.clone();
                let enter_opens = picked_row_opens;
                move |event| match event.key().to_string().as_str() {
                    "Enter" => {
                        event.prevent_default();
                        if enter_opens { open_picked() } else { load_picked(event.modifiers().shift()) }
                    }
                    "Escape" => {
                        library.0.stop_audition();
                        library.0.leave_target();
                    }
                    // With a key held they're the window's.
                    "ArrowDown" | "ArrowUp" if event.modifiers().is_empty() => {
                        event.prevent_default();
                        event.stop_propagation();
                        step(if event.key().to_string() == "ArrowDown" { 1 } else { -1 }, false);
                    }
                    "ArrowRight" if event.modifiers().is_empty() => {
                        event.stop_propagation();
                        open_picked();
                    }
                    "ArrowLeft" if event.modifiers().is_empty() => {
                        event.stop_propagation();
                        let at = place.peek().clone();
                        if let Some(left) = at.path.last().cloned() {
                            let up = at.up_to(at.path.len() - 1);
                            picked.set(Some((up.path.clone(), left)));
                            place.set(up);
                        }
                    }
                    _ => {}
                }
            },
            // What it follows, and whether it follows the selection. Under a
            // finger the line saying where things go stands for it.
            if !(touch && target.is_some()) {
                div { style: "flex:none; height:30px; display:flex; align-items:center; gap:8px; padding:0 10px; border-bottom:1px solid {RULE};",
                    span { style: "flex:none; font-weight:600;", "Browser" }
                    span { style: "flex:1 1 auto; min-width:0; color:{DIM}; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{label}" }
                    if follows {
                        div {
                            "data-browser-link": "{linked()}",
                            title: if linked() { "Following the selection: press to stay put" } else { "Staying put: press to follow the selection" },
                            style: "flex:none; width:24px; height:20px; display:flex; align-items:center; justify-content:center; border-radius:5px; cursor:pointer; background:{link_ground};",
                            onclick: move |_| linked.toggle(),
                            svg { width: "13", height: "13", view_box: "0 0 16 16", style: "width:13px; height:13px;",
                                path { d: "M6.5 9.5 9.5 6.5M7 4.5l1.5-1.5a2.5 2.5 0 0 1 3.5 3.5L10.5 8M9 11.5 7.5 13A2.5 2.5 0 0 1 4 9.5L5.5 8", fill: "none", stroke: "#ffffff", stroke_width: "1.5", stroke_linecap: "round" }
                            }
                        }
                    }
                }
            }
            // The slot or the gap it was opened for.
            if let Some(target) = target.clone().filter(|_| touch) {
                div { "data-browser-target": "{target}", style: "flex:none; height:52px; display:flex; align-items:center; padding:0 6px 0 16px;",
                    span { style: "flex:1 1 auto; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; font-size:17px; font-weight:600;", "{target}" }
                    button {
                        "data-browser-target-leave": "",
                        aria_label: "Close",
                        style: "flex:none; width:44px; height:44px; padding:0; display:flex; align-items:center; justify-content:center; border:0; background:transparent; color:{DIM}; cursor:pointer;",
                        onclick: { let library = library.clone(); move |_| { library.0.stop_audition(); library.0.leave_target(); } },
                        Lines { path: "M3.5 3.5l9 9M12.5 3.5l-9 9", size: 18 }
                    }
                }
            } else if let Some(target) = target {
                div { "data-browser-target": "{target}", style: "flex:none; height:{tall}px; display:flex; align-items:center; gap:8px; padding:0 4px 0 10px; background:#1f3a6e; color:#ffffff;",
                    span { style: "flex:1 1 auto; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{target}" }
                    button {
                        "data-browser-target-leave": "",
                        title: "Go back to the selected track",
                        aria_label: "Go back to the selected track",
                        style: "flex:none; width:{tall}px; height:{tall}px; padding:0; border:0; background:transparent; color:#ffffff; font-size:14px; cursor:pointer;",
                        onclick: { let library = library.clone(); move |_| { library.0.stop_audition(); library.0.leave_target(); } },
                        "×"
                    }
                }
            }
            // The search, and its chips; under a finger, what kind of thing is
            // listed is chosen beside it.
            div { style: "flex:none; padding:{top_room}; display:flex; flex-direction:column; gap:6px;",
                div { style: "display:flex; gap:6px; align-items:center;",
                    if touch {
                        button {
                            "data-browser-choice": "{at.source}",
                            aria_label: "What's listed: {source_name}",
                            aria_expanded: "{choosing()}",
                            style: "flex:0 1 auto; min-width:0; height:44px; padding:0 10px 0 0; display:flex; align-items:center; gap:6px; border:0; background:transparent; color:{TEXT}; font-size:16px; cursor:pointer;",
                            onclick: move |_| choosing.toggle(),
                            span { style: "min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{source_name}" }
                            Lines { path: if choosing() { "M3.5 10.5L8 6l4.5 4.5" } else { "M3.5 6L8 10.5 12.5 6" }, size: 14 }
                        }
                    }
                    input {
                        "data-browser-search": "",
                        r#type: "text",
                        placeholder: "Search",
                        value: "{asked.text}",
                        style: "flex:1 1 0; color:{TEXT}; {search_look}",
                        oninput: move |event| {
                            choosing.set(false);
                            query.write().text = event.value();
                        },
                        onkeydown: move |event| {
                            match event.key().to_string().as_str() {
                                "Escape" => query.set(Query::default()),
                                // The letters' own.
                                "ArrowLeft" | "ArrowRight" => event.stop_propagation(),
                                _ => {}
                            }
                        },
                    }
                    button {
                        "data-browser-filter": "{filtering()}",
                        title: "Filter by tag",
                        aria_label: "Filter by tag",
                        aria_pressed: "{filtering()}",
                        style: "flex:none; padding:0; display:flex; align-items:center; justify-content:center; cursor:pointer; {filter_look}",
                        onclick: move |_| {
                            choosing.set(false);
                            filtering.toggle();
                            if !*filtering.peek() {
                                query.write().tags.clear();
                            }
                        },
                        Lines { path: "M2.5 4h11M4.5 8h7M6.5 12h3", size: filter_size }
                    }
                }
                if !asked.tags.is_empty() || !chips.is_empty() {
                    div { style: "display:flex; flex-wrap:wrap; gap:4px;",
                        for tag in asked.tags.clone() {
                            Chip { key: "on{tag}", tag: tag.clone(), on: true, touch, onpress: move |tag: String| query.write().toggle(&tag) }
                        }
                        for tag in chips {
                            Chip { key: "{tag}", tag: tag.clone(), on: false, touch, onpress: move |tag: String| query.write().toggle(&tag) }
                        }
                    }
                }
            }
            div { style: "flex:1 1 0; min-height:0; display:flex;",
                // The sources.
                if touch && choosing() {
                    div { "data-browser-sources": "choice", style: "flex:1 1 0; min-width:0; overflow-y:scroll; padding-bottom:8px;",
                        for (source, divides) in divided(&sources) {
                            {
                                let id = source.id.clone();
                                let mut choose = choose.clone();
                                let on = source.id == at.source;
                                rsx! {
                                    Fragment { key: "{source.id}",
                                        if divides {
                                            div { "data-browser-divider": "", style: "height:1px; margin:4px 16px; background:{GLASS};" }
                                        }
                                        button {
                                            "data-browser-source": "{source.id}",
                                            aria_pressed: "{on}",
                                            style: "width:100%; height:44px; display:flex; align-items:center; gap:14px; padding:0 16px; border:0; background:transparent; color:{TEXT}; font-size:16px; text-align:left; cursor:pointer;",
                                            onclick: move |_| choose(&id),
                                            Glyph { kind: source.kind, ink: DIM.to_owned(), size: 20 }
                                            span { style: "flex:1 1 0; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{source.name}" }
                                            if on {
                                                Lines { path: "M3 8.5l3.5 3.5L13 4.5", size: 16 }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if !touch {
                    div { "data-browser-sources": if rail { "rail" } else { "named" }, style: "flex:none; width:{source_wide}px; box-sizing:border-box; padding:{source_pad}; display:flex; flex-direction:column; gap:1px; border-right:1px solid {RULE}; background:{SIDE}; overflow-y:scroll;",
                        for (source, divides) in divided(&sources) {
                            {
                                let on = source.id == at.source;
                                let id = source.id.clone();
                                let mut choose = choose.clone();
                                let (ground, ink) = if on { (RAISED, TEXT) } else { ("transparent", DIM) };
                                rsx! {
                                    Fragment { key: "{source.id}",
                                        if divides {
                                            div { "data-browser-divider": "", style: "flex:none; height:1px; margin:3px 4px; background:{RULE};" }
                                        }
                                        div {
                                            class: "fts-browse-source",
                                            "data-browser-source": "{source.id}",
                                            title: "{source.name}",
                                            aria_label: "{source.name}",
                                            style: "flex:none; height:{source_tall}px; display:flex; align-items:center; justify-content:{source_sits}; gap:6px; padding:{source_room}; border-radius:5px; cursor:pointer; background:{ground}; color:{ink};",
                                            onclick: move |_| choose(&id),
                                            Glyph { kind: source.kind, ink: ink.to_owned() }
                                            if !rail {
                                                span { style: "flex:1 1 auto; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{source.name}" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if !(touch && choosing()) {
                    div { style: "flex:1 1 0; min-width:0; display:flex; flex-direction:column;",
                        // The path bar: the source, then each step in. Under a
                        // finger the source is said above, and one row goes back.
                        if let Some(step) = steps.last().filter(|_| touch) {
                            button {
                                "data-browser-back": "",
                                aria_label: "Back from {step}",
                                style: "flex:none; height:44px; display:flex; align-items:center; gap:14px; padding:0 16px; border:0; background:transparent; color:{TEXT}; font-size:16px; font-weight:600; text-align:left; cursor:pointer;",
                                onclick: move |_| {
                                    let at = place.peek().clone();
                                    place.set(at.up_to(at.path.len().saturating_sub(1)));
                                    query.set(Query::default());
                                    picked.set(None);
                                    files.write().clear();
                                },
                                Lines { path: "M10.5 3.5L6 8l4.5 4.5", size: 20 }
                                span { style: "flex:1 1 0; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{step}" }
                            }
                        }
                        if !touch {
                            div { "data-browser-path": "", style: "flex:none; min-height:24px; display:flex; align-items:center; flex-wrap:wrap; gap:2px; padding:2px 8px; color:{DIM}; border-bottom:1px solid {RULE};",
                                span {
                                    style: "cursor:pointer; color:{top_ink};",
                                    onclick: move |_| {
                                        let up = place.peek().up_to(0);
                                        place.set(up);
                                    },
                                    "{source_name}"
                                }
                                for (depth, step, ink) in steps.into_iter().enumerate().map(|(depth, step)| (depth, step, if depth + 1 == depth_now { TEXT } else { DIM })) {
                                    span { key: "{depth}", style: "display:flex; align-items:center; gap:2px;",
                                        span { "›" }
                                        span {
                                            style: "cursor:pointer; color:{ink};",
                                            onclick: move |_| {
                                                let up = place.peek().up_to(depth + 1);
                                                place.set(up);
                                            },
                                            "{step}"
                                        }
                                    }
                                }
                            }
                        }
                        // What's here, or what search found.
                        div { "data-browser-list": "", style: "flex:1 1 0; min-height:0; overflow-y:scroll; padding:{list_room};",
                            if rows.is_empty() {
                                div { style: "padding:10px; color:{DIM};", if asked.is_empty() { "Nothing here" } else { "Nothing found" } }
                            }
                            for (said, path, item) in headed(rows, asked.is_empty() && order == Order::Listed) {
                                Fragment { key: "{path.join(\"/\")}/{item.id}",
                                    if let Some(said) = said {
                                        div { "data-browser-heading": "{said}", style: "padding:8px 16px 2px; color:{DIM}; font-size:13px;", "{said}" }
                                    }
                                    Row {
                                        touch,
                                        tap_loads: library.0.tap_loads(&item),
                                        path: path.clone(),
                                        item: item.clone(),
                                        searching: !asked.is_empty(),
                                        adds_to: adds_to.clone(),
                                        tall,
                                        picked: if item.kind.media() {files.read().iter().any(|(p,f)|p==&path&&f.id==item.id)} else {picked() == Some((path.clone(), item.id.clone()))},
                                        ondown: {
                                            let library=library.clone();
                                            move |(path,item,extend):(Vec<String>,Item,bool)|{
                                                if !item.kind.media() {
                                                    library.0.press_row(&place.peek().source, &path, &item);
                                                    return;
                                                }
                                                let mut selected=files.write();
                                                if let Some(i)=selected.iter().position(|(p,f)|p==&path&&f.id==item.id){
                                                    if extend{selected.remove(i);}
                                                }else{
                                                    if !extend{selected.clear()}
                                                    selected.push((path,item));
                                                }
                                                library.0.press_files(&place.peek().source,&selected);
                                            }
                                        },
                                        onpress: {
                                            let library = library.clone();
                                            move |(path, item): (Vec<String>, Item)| {
                                                let source = place.peek().source.clone();
                                                if !item.kind.media() {files.write().clear();}
                                                picked.set(Some((path.clone(), item.id.clone())));
                                                if hears {
                                                    library.0.audition(&source, &path, &item);
                                                }
                                            }
                                        },
                                        onopen: move |(path, item): (Vec<String>, Item)| {
                                            let source = place.peek().source.clone();
                                            place.set(Place { source, path }.inside(&item.id));
                                            query.set(Query::default());
                                            picked.set(None); files.write().clear();
                                        },
                                        onload: {
                                            let library = library.clone();
                                            move |(path, item): (Vec<String>, Item)| {
                                                let source = place.peek().source.clone();
                                                library.0.load(&source, &path, &item);
                                            }
                                        },
                                    }
                                }
                            }
                        }
                        if left_out > 0 {
                            div { "data-browser-left-out": "{left_out}", style: "flex:none; padding:5px 10px; color:{DIM}; border-top:1px solid {RULE};", "{left_out} more: search for them" }
                        }
                        // The footer: how many, and what can be done here.
                        if footed {
                            div { "data-browser-footer": "", style: "flex:none; min-height:28px; display:flex; align-items:center; gap:6px; padding:3px 8px; border-top:1px solid {RULE}; color:{DIM}; font-size:11px;",
                                if let Some((act, name)) = asking() {
                                    input {
                                        "data-browser-name": "",
                                        r#type: "text",
                                        value: "{name}",
                                        style: "flex:1 1 auto; min-width:0; height:22px; padding:0 7px; border-radius:5px; border:1px solid {LIT}; background:{SIDE}; color:{TEXT}; font-size:12px;",
                                        oninput: move |event| {
                                            if let Some((_, name)) = asking.write().as_mut() {
                                                *name = event.value();
                                            }
                                        },
                                        onkeydown: {
                                            let act = act.clone();
                                            let do_act = do_act.clone();
                                            move |event: KeyboardEvent| match event.key().to_string().as_str() {
                                                "Enter" => {
                                                    event.prevent_default();
                                                    let name = asking.peek().as_ref().map(|(_, name)| name.trim().to_owned()).unwrap_or_default();
                                                    asking.set(None);
                                                    if !name.is_empty() {
                                                        do_act(act.clone(), Some(name));
                                                    }
                                                }
                                                "Escape" => asking.set(None),
                                                _ => {}
                                            }
                                        },
                                    }
                                    span { style: "flex:none;", "↩︎" }
                                } else {
                                    button {
                                        "data-browser-hears": "{hears}",
                                        title: if hears { "Hear a row as it's picked: on" } else { "Hear a row as it's picked: off" },
                                        aria_label: "Hear a row as it's picked",
                                        aria_pressed: "{hears}",
                                        style: "flex:none; width:{act_tall}px; height:{act_tall}px; padding:0; display:flex; align-items:center; justify-content:center; border:0; border-radius:5px; background:transparent; color:{hears_ink}; cursor:pointer;",
                                        onclick: { let library = library.clone(); move |_| {
                                            let on = !setting.peek().hears;
                                            setting.write().hears = on;
                                            if !on { library.0.stop_audition(); }
                                        } },
                                        svg { width: "14", height: "14", view_box: "0 0 16 16", style: "width:14px; height:14px;",
                                            path { d: if hears { "M2.5 6h2.5l3-2.5v9L5 10H2.5zM10.5 6a3 3 0 0 1 0 4M12.3 4.2a5.5 5.5 0 0 1 0 7.6" } else { "M2.5 6h2.5l3-2.5v9L5 10H2.5zM11 6l3.5 4M14.5 6L11 10" }, fill: "none", stroke: "currentColor", stroke_width: "1.3", stroke_linejoin: "round", stroke_linecap: "round" }
                                        }
                                    }
                                    if !touch {
                                        span { style: "flex:0 1 auto; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{count_said}" }
                                        button {
                                            "data-browser-order": "{order.said()}",
                                            title: "Sorted by {order.said()}: press for {order.next().said()}",
                                            style: "flex:0 1 auto; min-width:0; height:{act_tall}px; padding:0 4px; border:0; background:transparent; color:{DIM}; font-size:11px; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; cursor:pointer;",
                                            onclick: move |_| setting.write().order = order.next(),
                                            "by {order.said()}"
                                        }
                                    }
                                    div { style: "flex:1 1 0;" }
                                    if touch && picked_row_loads {
                                        button {
                                            "data-browser-use": "",
                                            style: "flex:none; height:44px; padding:0 22px; border:0; border-radius:22px; background:{BRIGHT}; color:{GROUND}; font-size:16px; font-weight:600;",
                                            onclick: { let load = load_picked.clone(); move |_| load(false) },
                                            "Use"
                                        }
                                    }
                                    for act in acts {
                                        {
                                            let pressed = act.clone();
                                            let do_act = do_act.clone();
                                            rsx! {
                                                div {
                                                    key: "{act.id}",
                                                    class: "fts-browse-chip",
                                                    "data-browser-act": "{act.id}",
                                                    style: "flex:none; height:{act_tall}px; display:flex; align-items:center; padding:0 {act_room}px; border-radius:5px; border:1px solid {act_edge}; color:{TEXT}; cursor:pointer;",
                                                    onclick: move |_| match pressed.asks.clone() {
                                                        Some(name) => asking.set(Some((pressed.clone(), name))),
                                                        None => do_act(pressed.clone(), None),
                                                    },
                                                    "{act.label}"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// `rows`, each with what's said over it: where those used lately begin, and
/// where the rest do. Only as the library lists them (`listed`).
fn headed(rows: Vec<(Vec<String>, Item)>, listed: bool) -> Vec<(Option<&'static str>, Vec<String>, Item)> {
    let mut before = None;
    let mut out = Vec::with_capacity(rows.len());
    for (path, item) in rows {
        let said = match (before, item.recent) {
            _ if !listed => None,
            (None | Some(false), true) => Some("Recently used"),
            (Some(true), false) => Some("All"),
            _ => None,
        };
        before = Some(item.recent);
        out.push((said, path, item));
    }
    out
}

/// The sources, each with whether a line goes over it: the first of its group.
fn divided(sources: &[Source]) -> Vec<(Source, bool)> {
    let before = std::iter::once(None).chain(sources.iter().map(|source| Some(source.group)));
    sources
        .iter()
        .zip(before)
        .map(|(source, before)| (source.clone(), before.is_some_and(|before| before != source.group)))
        .collect()
}

/// One row: its glyph (in its colour), its name, its detail; lit while
/// picked, a dot while it's live. Its + is dim with nothing to add to
/// (`adds_to`), its arrow at the right edge.
#[component]
fn Row(
    path: Vec<String>,
    item: Item,
    searching: bool,
    adds_to: Option<String>,
    tall: u32,
    touch: bool,
    tap_loads: bool,
    picked: bool,
    ondown: EventHandler<(Vec<String>, Item, bool)>,
    onpress: EventHandler<(Vec<String>, Item)>,
    onopen: EventHandler<(Vec<String>, Item)>,
    onload: EventHandler<(Vec<String>, Item)>,
) -> Element {
    let ink = item.colour.clone().unwrap_or_else(|| DIM.to_owned());
    let (ground, text) = match (picked, touch) {
        (true, true) => (GLASS, BRIGHT),
        (true, false) => (LIT, "#ffffff"),
        (false, _) => ("transparent", TEXT),
    };
    let class = if picked || touch { "" } else { "fts-browse-row" };
    let dim = if picked && !touch { "#dbe6ff" } else { DIM };
    // A finger's rows go from edge to edge.
    let (gap, room, round, glyph, small) = if touch { (14, 16, 0, 20, 13) } else { (7, 7, 5, 13, 11) };
    let detailed = !item.detail.is_empty() && (searching || item.kind != Kind::Folder);
    let name_grows = u8::from(!detailed);
    let (add_tip, add_class, add_look) = match adds_to {
        Some(to) => (format!("Add to {to}"), "fts-browse-chip", "cursor:pointer;"),
        None => ("No track selected".to_owned(), "", "cursor:default; opacity:0.4;"),
    };
    let (open_wide, open_out) = if touch { (44, 12) } else { (16, 6) };
    let down = (path, item.clone());
    let (pressing, loading, adding, opening) = (down.clone(), down.clone(), down.clone(), down.clone());
    // A double press on a folder opens it with the first: the second falls on
    // the row that came under the pointer, and doesn't load that.
    let mut presses = use_signal(|| 0_u32);
    // Picked by a key, it comes into sight; by a press, it's in it.
    let mut drawn = use_signal(|| None::<std::rc::Rc<MountedData>>);
    use_effect(use_reactive!(|picked| {
        if let Some(row) = drawn.peek().clone().filter(|_| picked) {
            spawn(async move {
                let nearest = ScrollToOptions {
                    behavior: ScrollBehavior::Instant,
                    vertical: ScrollLogicalPosition::Nearest,
                    horizontal: ScrollLogicalPosition::Nearest,
                };
                // Not in sight is all that's lost.
                let _ = row.scroll_to_with_options(nearest).await;
            });
        }
    }));
    rsx! {
        div {
            class,
            onmounted: move |event| drawn.set(Some(event.data())),
            "data-browser-item": "{item.name}",
            "data-browser-kind": "{item.kind:?}",
            "data-picked": "{picked}",
            title: item.said(),
            style: "height:{tall}px; display:flex; align-items:center; gap:{gap}px; padding:0 {room}px; border-radius:{round}px; cursor:default; background:{ground}; color:{text};",
            onmousedown: move |e| {
                presses += 1;
                if down.1.kind.media() || down.1.kind.drags() {
                    ondown.call((down.0.clone(), down.1.clone(), e.modifiers().ctrl() || e.modifiers().meta()));
                }
            },
            onclick: move |_| {
                let press = if pressing.1.press_opens() {
                    onopen
                } else if tap_loads {
                    onload
                } else {
                    onpress
                };
                press.call(pressing.clone());
            },
            ondoubleclick: move |_| {
                if *presses.peek() > 1 && !tap_loads && !loading.1.press_opens() {
                    onload.call(loading.clone());
                }
            },
            Glyph { kind: item.kind, symbol: item.symbol, ink: if picked && !touch { "#ffffff".to_owned() } else { ink }, size: glyph }
            span { style: "flex:{name_grows} 1 auto; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{item.name}" }
            if detailed {
                span { style: "flex:1 1 auto; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; color:{dim}; font-size:{small}px;", "{item.detail}" }
            }
            if item.live {
                div { title: "In use", style: "flex:none; width:6px; height:6px; border-radius:3px; background:#22c55e;" }
            }
            // Under a finger the whole row does it.
            if item.adds && !touch {
                div {
                    "data-browser-add": "{item.name}",
                    title: add_tip,
                    class: add_class,
                    style: "flex:none; width:18px; height:16px; display:flex; align-items:center; justify-content:center; border-radius:4px; border:1px solid {RULE}; color:{TEXT}; font-size:12px; {add_look}",
                    onclick: move |event| {
                        event.stop_propagation();
                        onload.call(adding.clone());
                    },
                    // Two quick presses are two adds, not the row's as well.
                    ondoubleclick: move |event| event.stop_propagation(),
                    "+"
                }
            }
            if item.opens {
                div {
                    "data-browser-open": "{item.name}",
                    // As tall as the row and wider than the sign, to press.
                    style: "flex:none; width:{open_wide}px; height:{tall}px; margin:0 -{open_out}px 0 -6px; display:flex; align-items:center; justify-content:center; color:{dim}; cursor:pointer;",
                    onclick: move |event| {
                        event.stop_propagation();
                        onopen.call(opening.clone());
                    },
                    ondoubleclick: move |event| event.stop_propagation(),
                    "›"
                }
            }
        }
    }
}

/// A tag chip: lit while it filters.
#[component]
fn Chip(tag: String, on: bool, touch: bool, onpress: EventHandler<String>) -> Element {
    let (ground, ink, border) = if on { (LIT, "#ffffff", LIT) } else { ("transparent", DIM, RULE) };
    let pressed = tag.clone();
    let (tall, room, round, letters) = if touch { (36, 14, 18, 14) } else { (18, 7, 9, 11) };
    rsx! {
        div {
            class: "fts-browse-chip",
            "data-browser-chip": "{tag}",
            style: "height:{tall}px; display:flex; align-items:center; gap:4px; padding:0 {room}px; border-radius:{round}px; border:1px solid {border}; background:{ground}; color:{ink}; font-size:{letters}px; cursor:pointer;",
            onclick: move |_| onpress.call(pressed.clone()),
            "{tag}"
            if on {
                span { "×" }
            }
        }
    }
}

/// A sign of a few lines, in the colour of the letters it's among.
#[component]
fn Lines(path: String, size: u32) -> Element {
    rsx! {
        svg { width: "{size}", height: "{size}", view_box: "0 0 16 16", style: "flex:none; width:{size}px; height:{size}px; pointer-events:none;",
            path { d: path, fill: "none", stroke: "currentColor", stroke_width: "1.5", stroke_linecap: "round", stroke_linejoin: "round" }
        }
    }
}

/// An item's glyph: its own `symbol`, or its kind's.
#[component]
fn Glyph(kind: Kind, ink: String, #[props(default)] symbol: Option<&'static str>, #[props(default = 13)] size: u32) -> Element {
    let path = symbol.unwrap_or(match kind {
        Kind::Folder => "M2 4.5h4l1.5 1.5H14v6.5H2z",
        Kind::Rig => "M3 3h10v10H3zM6 3v10M10 3v10",
        Kind::Module => "M2.5 3.5h11v9h-11zM2.5 6.5h11",
        Kind::Slot => "M4 4h8v8H4z",
        Kind::Block => "M3.5 5.5h9v7h-9zM6 3.5h4v2H6z",
        Kind::Plugin => "M5.5 2.5v3M10.5 2.5v3M3.5 5.5h9v2.5a4.5 4.5 0 0 1-9 0zM8 12.5v1.5",
        Kind::Preset => "M4 3h8v10l-4-3-4 3z",
        Kind::Session => "M3 2.5h7l3 3v8H3zM10 2.5v3h3",
        Kind::Recent => "M8 2.5a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11M8 5v3.2l2.2 1.3",
        Kind::Instrument => "M2.5 4h11v8h-11zM5.2 4v4.5M8 4v4.5M10.8 4v4.5",
        Kind::Setlist => "M3 4h10M3 8h10M3 12h7",
        Kind::Audio => "M2.5 8h1.5l1.5-4 2 8 2-6 1.5 3 1-1h1.5",
        Kind::Midi => "M2.5 3.5h11v9h-11zM6 3.5v5.5M10 3.5v5.5M6 9v3.5M10 9v3.5",
        Kind::Snapshot => "M3 4h10v8.5H3zM6 4l1-1.5h2L10 4M8 6.3a2 2 0 1 0 0 4 2 2 0 0 0 0-4",
        Kind::File => "M4 2.5h5l3 3v8H4z",
        Kind::Template => "M2.5 3.5h11M5.5 7h8M5.5 10.5h8M2.5 3.5v7h3",
    });
    rsx! {
        svg { width: "{size}", height: "{size}", view_box: "0 0 16 16", style: "flex:none; width:{size}px; height:{size}px;",
            path { d: path, fill: "none", stroke: ink, stroke_width: "1.4", stroke_linejoin: "round", stroke_linecap: "round" }
        }
    }
}
