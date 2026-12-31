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
//! Narrow, or under a finger (`touch`), its sources are a rail of icons.

use dioxus::prelude::*;

use crate::model::{Act, Focus, Item, Kind, Libraries, Place, Query, found, stepped, tags_of};

/// What the selection asks the browser to show, in context: an inspector
/// sets it as its slot or module is picked (Logic's Browser Focus).
#[derive(Clone, Copy)]
pub struct BrowseFocus(pub Signal<Option<Focus>>);

/// The pick moved from outside it (a key, a footer's arrows), in context: how
/// many rows in all since it was made, each step heard.
#[derive(Clone, Copy)]
pub struct BrowseStep(pub Signal<i32>);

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
    let rows: Vec<(Vec<String>, Item)> = if asked.is_empty() {
        here.iter().cloned().map(|item| (at.path.clone(), item)).collect()
    } else {
        found(library.0.as_ref(), &at, &asked, MOST)
    };
    // Only while something's searched for: walking in moves nothing down.
    let chips: Vec<String> = if asked.is_empty() {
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
    let rail = touch || across().is_some_and(|across| across < NARROW);
    let (tall, source_tall, source_wide) = match (touch, rail) {
        (true, _) => (44, 44, 48),
        (false, true) => (24, 28, 34),
        (false, false) => (24, 24, 108),
    };
    let (act_tall, act_room) = if touch { (36, 14) } else { (20, 8) };
    let search_tall = if touch { 40 } else { 26 };
    let (source_pad, source_sits, source_room) = if rail {
        ("2px", "center", "0")
    } else {
        ("4px", "flex-start", "0 6px")
    };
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
    // The row picked, if it's among these, and what can be done here.
    let picked_row = picked().and_then(|(path, id)| rows.iter().find(|(at_path, item)| *at_path == path && item.id == id).cloned());
    let picked_row_loads = picked_row.as_ref().is_some_and(|(_, item)| !item.press_opens());
    let picked_row_opens = picked_row.as_ref().is_some_and(|(_, item)| item.press_opens());
    let acts = library.0.acts(
        &at.source,
        picked_row.as_ref().map_or(at.path.as_slice(), |(path, _)| path.as_slice()),
        picked_row.as_ref().map(|(_, item)| item),
    );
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
            if item.kind == Kind::Audio {
                files.write().push((path.clone(), item.clone()));
            }
            picked.set(Some((path.clone(), item.id.clone())));
            library.0.audition(&source, path, item);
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
            style: "position:relative; width:100%; height:100%; display:flex; flex-direction:column; background:{GROUND}; color:{TEXT}; font-size:12px; outline:none; min-width:0; min-height:0;",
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
            if let Some(target) = target {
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
            // The search, and its chips.
            div { style: "flex:none; padding:8px 10px 4px; display:flex; flex-direction:column; gap:6px;",
                input {
                    "data-browser-search": "",
                    r#type: "text",
                    placeholder: "Search",
                    value: "{asked.text}",
                    style: "height:{search_tall}px; padding:0 9px; border-radius:7px; border:1px solid {RULE}; background:{SIDE}; color:{TEXT}; font-size:12px;",
                    oninput: move |event| query.write().text = event.value(),
                    onkeydown: move |event| {
                        match event.key().to_string().as_str() {
                            "Escape" => query.set(Query::default()),
                            // The letters' own.
                            "ArrowLeft" | "ArrowRight" => event.stop_propagation(),
                            _ => {}
                        }
                    },
                }
                if !asked.tags.is_empty() || !chips.is_empty() {
                    div { style: "display:flex; flex-wrap:wrap; gap:4px;",
                        for tag in asked.tags.clone() {
                            Chip { key: "on{tag}", tag: tag.clone(), on: true, onpress: move |tag: String| query.write().toggle(&tag) }
                        }
                        for tag in chips {
                            Chip { key: "{tag}", tag: tag.clone(), on: false, onpress: move |tag: String| query.write().toggle(&tag) }
                        }
                    }
                }
            }
            div { style: "flex:1 1 0; min-height:0; display:flex;",
                // The sources.
                div { "data-browser-sources": if rail { "rail" } else { "named" }, style: "flex:none; width:{source_wide}px; box-sizing:border-box; padding:{source_pad}; display:flex; flex-direction:column; gap:1px; border-right:1px solid {RULE}; background:{SIDE}; overflow-y:scroll;",
                    for source in sources.clone() {
                        {
                            let on = source.id == at.source;
                            let id = source.id.clone();
                            let library = library.clone();
                            let (ground, ink) = if on { (RAISED, TEXT) } else { ("transparent", DIM) };
                            rsx! {
                                div {
                                    key: "{source.id}",
                                    class: "fts-browse-source",
                                    "data-browser-source": "{source.id}",
                                    title: "{source.name}",
                                    aria_label: "{source.name}",
                                    style: "flex:none; height:{source_tall}px; display:flex; align-items:center; justify-content:{source_sits}; gap:6px; padding:{source_room}; border-radius:5px; cursor:pointer; background:{ground}; color:{ink};",
                                    onclick: move |_| {
                                        library.0.stop_audition();
                                        place.set(Place::at(&id));
                                        query.set(Query::default());
                                        picked.set(None); files.write().clear();
                                    },
                                    Glyph { kind: source.kind, ink: ink.to_owned() }
                                    if !rail {
                                        span { style: "flex:1 1 auto; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{source.name}" }
                                    }
                                }
                            }
                        }
                    }
                }
                div { style: "flex:1 1 0; min-width:0; display:flex; flex-direction:column;",
                    // The path bar: the source, then each step in.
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
                    // What's here, or what search found.
                    div { "data-browser-list": "", style: "flex:1 1 0; min-height:0; overflow-y:scroll; padding:3px;",
                        if rows.is_empty() {
                            div { style: "padding:10px; color:{DIM};", if asked.is_empty() { "Nothing here" } else { "Nothing found" } }
                        }
                        for (path, item) in rows {
                            Row {
                                key: "{path.join(\"/\")}/{item.id}",
                                path: path.clone(),
                                item: item.clone(),
                                searching: !asked.is_empty(),
                                adds_to: adds_to.clone(),
                                tall,
                                picked: if item.kind==Kind::Audio {files.read().iter().any(|(p,f)|p==&path&&f.id==item.id)} else {picked() == Some((path.clone(), item.id.clone()))},
                                ondown: {
                                    let library=library.clone();
                                    move |(path,item,extend):(Vec<String>,Item,bool)|{
                                        if item.kind != Kind::Audio {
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
                                        if item.kind!=Kind::Audio{files.write().clear();}
                                        picked.set(Some((path.clone(), item.id.clone())));
                                        library.0.audition(&source, &path, &item);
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
                    // The footer: how many, and what can be done here.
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
                            span { style: "flex:1 1 auto; min-width:0; white-space:nowrap;", "{count_said}" }
                            if touch && picked_row_loads {
                                button {
                                    "data-browser-use": "",
                                    style: "flex:none; height:36px; padding:0 18px; border:0; border-radius:18px; background:{LIT}; color:#ffffff; font-size:14px;",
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
                                            style: "flex:none; height:{act_tall}px; display:flex; align-items:center; padding:0 {act_room}px; border-radius:5px; border:1px solid {RULE}; color:{TEXT}; cursor:pointer;",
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
    picked: bool,
    ondown: EventHandler<(Vec<String>, Item, bool)>,
    onpress: EventHandler<(Vec<String>, Item)>,
    onopen: EventHandler<(Vec<String>, Item)>,
    onload: EventHandler<(Vec<String>, Item)>,
) -> Element {
    let ink = item.colour.clone().unwrap_or_else(|| DIM.to_owned());
    let (ground, text) = if picked { (LIT, "#ffffff") } else { ("transparent", TEXT) };
    let class = if picked { "" } else { "fts-browse-row" };
    let dim = if picked { "#dbe6ff" } else { DIM };
    let detailed = !item.detail.is_empty() && (searching || item.kind != Kind::Folder);
    let name_grows = u8::from(!detailed);
    let (add_tip, add_class, add_look) = match adds_to {
        Some(to) => (format!("Add to {to}"), "fts-browse-chip", "cursor:pointer;"),
        None => ("No track selected".to_owned(), "", "cursor:default; opacity:0.4;"),
    };
    // A finger's.
    let (add_wide, add_tall, open_wide) = if tall > 40 { (44, 34, 44) } else { (18, 16, 16) };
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
            style: "height:{tall}px; display:flex; align-items:center; gap:7px; padding:0 7px; border-radius:5px; cursor:default; background:{ground}; color:{text};",
            onmousedown: move |e| {
                presses += 1;
                if down.1.kind == Kind::Audio || down.1.kind.drags() {
                    ondown.call((down.0.clone(), down.1.clone(), e.modifiers().ctrl() || e.modifiers().meta()));
                }
            },
            onclick: move |_| {
                let press = if pressing.1.press_opens() { onopen } else { onpress };
                press.call(pressing.clone());
            },
            ondoubleclick: move |_| {
                if *presses.peek() > 1 && !loading.1.press_opens() {
                    onload.call(loading.clone());
                }
            },
            Glyph { kind: item.kind, ink: if picked { "#ffffff".to_owned() } else { ink } }
            span { style: "flex:{name_grows} 1 auto; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{item.name}" }
            if detailed {
                span { style: "flex:1 1 auto; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; color:{dim}; font-size:11px;", "{item.detail}" }
            }
            if item.live {
                div { title: "In use", style: "flex:none; width:6px; height:6px; border-radius:3px; background:#22c55e;" }
            }
            if item.adds {
                div {
                    "data-browser-add": "{item.name}",
                    title: add_tip,
                    class: add_class,
                    style: "flex:none; width:{add_wide}px; height:{add_tall}px; display:flex; align-items:center; justify-content:center; border-radius:4px; border:1px solid {RULE}; color:{TEXT}; font-size:12px; {add_look}",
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
                    style: "flex:none; width:{open_wide}px; height:{tall}px; margin:0 -6px; display:flex; align-items:center; justify-content:center; color:{dim}; cursor:pointer;",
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
fn Chip(tag: String, on: bool, onpress: EventHandler<String>) -> Element {
    let (ground, ink, border) = if on { (LIT, "#ffffff", LIT) } else { ("transparent", DIM, RULE) };
    let pressed = tag.clone();
    rsx! {
        div {
            class: "fts-browse-chip",
            "data-browser-chip": "{tag}",
            style: "height:18px; display:flex; align-items:center; gap:4px; padding:0 7px; border-radius:9px; border:1px solid {border}; background:{ground}; color:{ink}; font-size:11px; cursor:pointer;",
            onclick: move |_| onpress.call(pressed.clone()),
            "{tag}"
            if on {
                span { "×" }
            }
        }
    }
}

/// An item's glyph by its kind.
#[component]
fn Glyph(kind: Kind, ink: String) -> Element {
    let path = match kind {
        Kind::Folder => "M2 4.5h4l1.5 1.5H14v6.5H2z",
        Kind::Rig => "M3 3h10v10H3zM6 3v10M10 3v10",
        Kind::Module => "M2.5 3.5h11v9h-11zM2.5 6.5h11",
        Kind::Slot => "M4 4h8v8H4z",
        Kind::Block => "M3.5 5.5h9v7h-9zM6 3.5h4v2H6z",
        Kind::Plugin => "M5.5 2.5v3M10.5 2.5v3M3.5 5.5h9v2.5a4.5 4.5 0 0 1-9 0zM8 12.5v1.5",
        Kind::Preset => "M4 3h8v10l-4-3-4 3z",
        Kind::Session => "M3 2.5h7l3 3v8H3zM10 2.5v3h3",
        Kind::Setlist => "M3 4h10M3 8h10M3 12h7",
        Kind::Audio => "M2.5 8h1.5l1.5-4 2 8 2-6 1.5 3 1-1h1.5",
        Kind::File => "M4 2.5h5l3 3v8H4z",
        Kind::Template => "M2.5 3.5h11M5.5 7h8M5.5 10.5h8M2.5 3.5v7h3",
    };
    rsx! {
        svg { width: "13", height: "13", view_box: "0 0 16 16", style: "flex:none; width:13px; height:13px;",
            path { d: path, fill: "none", stroke: ink, stroke_width: "1.4", stroke_linejoin: "round", stroke_linecap: "round" }
        }
    }
}
