//! Menu — a dropdown's list of choices, dropped where it's asked for: a
//! heading over each group, a check beside what's chosen, a line between
//! groups. A row lights under the pointer and as the arrow keys move to
//! it; Enter picks it, Escape or a press outside shuts the menu.
//!
//! A row may open a submenu ([`MenuRow::Submenu`]): its rows fly out
//! beside it while the pointer is on it, or as the right arrow (or Enter)
//! opens it; the left arrow goes back. Every row is numbered in one count,
//! a submenu's rows straight after it ([`flatten`]), so a pick from inside
//! one is an index like any other.
//!
//! A menu given what typing finds (`finds`) has a line at its top that says
//! what's typed: any letter starts it, the list becomes the rows that say
//! it with the first lit, Enter picks that one, and Escape brings the menu
//! back before it shuts it.
//!
//! The list is drawn where its caller says (`left`, `top`), over a layer
//! that takes the press outside it, so a menu asked for by a right press or
//! from inside a clipped group drops where it was asked for and is never
//! cut off. Hover and the keys' highlight come from one stylesheet, as the
//! select's do.

use std::rc::Rc;

use dioxus::prelude::*;

use crate::menu_find::{MOST, found, keeps, typed};

/// The platform's own menus, where the app has them (a Mac's): a [`Menu`]
/// pops one up instead of drawing its own. Given its rows, where in the
/// window (points from its top left) and what to tell of the pick (the
/// row's index, or none when it's dismissed); `false` when it can't, and
/// the menu draws its own.
#[derive(Clone)]
pub struct NativeMenus(pub Rc<PopUp>);

/// What's told of a native menu's pick: the row's index, or none.
pub type Picked = Box<dyn FnOnce(Option<usize>)>;

/// Pops a native menu up: its rows, where, what to tell of the pick;
/// `false` when it can't.
pub type PopUp = dyn Fn(Vec<MenuRow>, (f64, f64), Picked) -> bool;

/// One row of a [`Menu`].
#[derive(Debug, Clone, PartialEq)]
pub enum MenuRow {
    /// A group's heading.
    Heading(String),
    /// A choice: `checked` draws its tick; one not `enabled` is shown, dim,
    /// and can't be picked.
    Item { label: String, checked: bool, enabled: bool },
    /// A choice with a colour of its own (`#rrggbb`), a dot before its label.
    Dotted {
        label: String,
        checked: bool,
        colour: &'static str,
    },
    /// A line between groups.
    Separator,
    /// Something to read, not pick: its label dim, its value beside it (an
    /// engine's device, its latency).
    Info { label: String, value: String },
    /// A row that opens more rows beside it (REAPER's input menu: MIDI ▸
    /// a device ▸ a channel). Numbered before its rows, which follow it.
    Submenu { label: String, rows: Vec<MenuRow> },
}

impl MenuRow {
    /// A choice that can be picked.
    #[must_use]
    pub fn item(label: impl Into<String>, checked: bool) -> MenuRow {
        MenuRow::Item {
            label: label.into(),
            checked,
            enabled: true,
        }
    }

    /// A submenu of `rows`.
    #[must_use]
    pub fn submenu(label: impl Into<String>, rows: Vec<MenuRow>) -> MenuRow {
        MenuRow::Submenu { label: label.into(), rows }
    }

    /// What it says, when it's a choice that can be picked.
    pub(crate) fn choice(&self) -> Option<&str> {
        match self {
            MenuRow::Item { label, enabled: true, .. } | MenuRow::Dotted { label, .. } => Some(label),
            _ => None,
        }
    }

    fn pickable(&self) -> bool {
        self.choice().is_some()
    }

    /// What the keys stop on: a choice, or a submenu with rows to open.
    fn reachable(&self) -> bool {
        match self {
            MenuRow::Submenu { rows, .. } => !rows.is_empty(),
            row => row.pickable(),
        }
    }

    /// How many rows it numbers: itself and every row inside it.
    fn count(&self) -> usize {
        match self {
            MenuRow::Submenu { rows, .. } => 1 + rows.iter().map(MenuRow::count).sum::<usize>(),
            _ => 1,
        }
    }
}

/// Every row of `rows`, a submenu's straight after it, each with the index
/// of the submenu it's in (none at the top): the one count a pick's index
/// is in.
#[must_use]
pub fn flatten(rows: &[MenuRow]) -> Vec<(&MenuRow, Option<usize>)> {
    fn walk<'a>(rows: &'a [MenuRow], parent: Option<usize>, out: &mut Vec<(&'a MenuRow, Option<usize>)>) {
        for row in rows {
            let at = out.len();
            out.push((row, parent));
            if let MenuRow::Submenu { rows, .. } = row {
                walk(rows, Some(at), out);
            }
        }
    }
    let mut out = Vec::new();
    walk(rows, None, &mut out);
    out
}

/// The submenus open to show row `n`: each it's inside, outermost first.
#[must_use]
pub fn path_to(rows: &[MenuRow], n: usize) -> Vec<usize> {
    let flat = flatten(rows);
    let mut path = Vec::new();
    let mut at = flat.get(n).and_then(|(_, parent)| *parent);
    while let Some(parent) = at {
        path.insert(0, parent);
        at = flat.get(parent).and_then(|(_, up)| *up);
    }
    path
}

/// The first row of submenu `n` the keys can stop on.
fn first_inside(rows: &[MenuRow], n: usize) -> Option<usize> {
    flatten(rows)
        .iter()
        .enumerate()
        .find(|(_, (row, parent))| *parent == Some(n) && row.reachable())
        .map(|(at, _)| at)
}

/// The row the keys move to from `from` (`down` or up) among the rows of
/// its own list (the top's from none) that can be picked or opened, round
/// from the last to the first; none when there are none.
#[must_use]
pub fn next_row(rows: &[MenuRow], from: Option<usize>, down: bool) -> Option<usize> {
    let flat = flatten(rows);
    let level = from.and_then(|from| flat.get(from)).and_then(|(_, parent)| *parent);
    let pickable: Vec<usize> = flat
        .iter()
        .enumerate()
        .filter(|(_, (row, parent))| *parent == level && row.reachable())
        .map(|(n, _)| n)
        .collect();
    let at = from.and_then(|from| pickable.iter().position(|n| *n == from));
    let next = match (at, down) {
        (None, true) => 0,
        (None, false) => pickable.len().checked_sub(1)?,
        (Some(at), true) => (at + 1) % pickable.len(),
        (Some(at), false) => (at + pickable.len() - 1) % pickable.len(),
    };
    pickable.get(next).copied()
}

/// Whether anything inside a submenu is ticked: its row is marked, so the
/// way to the choice made shows before it's opened.
fn rows_checked(rows: &[MenuRow]) -> bool {
    rows.iter().any(|row| match row {
        MenuRow::Item { checked, .. } | MenuRow::Dotted { checked, .. } => *checked,
        MenuRow::Submenu { rows, .. } => rows_checked(rows),
        MenuRow::Heading(_) | MenuRow::Separator | MenuRow::Info { .. } => false,
    })
}

/// What a row's style adds: nothing, or a dim row's colour.
const DIM: [&str; 2] = ["", "color:#5d6169;"];

/// How tall `row` is drawn, px.
fn row_height(row: &MenuRow) -> f64 {
    match row {
        MenuRow::Heading(_) => 24.0,
        MenuRow::Separator => 11.0,
        MenuRow::Info { .. } => 22.0,
        MenuRow::Item { .. } | MenuRow::Dotted { .. } | MenuRow::Submenu { .. } => 24.0,
    }
}

/// How tall a list of `rows` is, its box's padding and edges in it, px.
#[must_use]
pub fn list_height(rows: &[MenuRow]) -> f64 {
    rows.iter().map(row_height).sum::<f64>() + 2.0 * LIST_EDGE
}

/// How tall a menu of `rows` gets, whatever of `finds` is typed for, px.
#[must_use]
pub fn tallest(rows: &[MenuRow], finds: &[MenuRow]) -> f64 {
    // Nothing typed is said by every row: the most there can be of each.
    list_height(rows).max(list_height(&found(finds, "", MOST).rows))
}

/// How tall the line that says what's typed is, over a list, px.
pub const FIND: f64 = 28.0;

/// A list's padding and border, one side, px.
const LIST_EDGE: f64 = 6.0;

/// Where a list `width` by `height` asked for at `left`, `top` goes to be
/// whole inside `room` (its layer's width and height): moved left or up as
/// far as it must, never past the top left.
#[must_use]
pub fn within((left, top): (f64, f64), (width, height): (f64, f64), room: Option<(f64, f64)>) -> (f64, f64) {
    let Some((w, h)) = room else { return (left, top) };
    (left.min(w - width).max(0.0), top.min(h - height).max(0.0))
}

/// Where a submenu's list flies out, from its row, `row_top` down the list at
/// `list` (its layer's px): beside the list on the right, or on the left
/// where the right has no room, and up as far as it takes to be whole. Told
/// from the row's own corner, inside the list's edge.
#[must_use]
pub fn flyout(list: (f64, f64), row_top: f64, (width, height): (f64, f64), room: Option<(f64, f64)>) -> (f64, f64) {
    let row = (list.0 + LIST_EDGE, list.1 + row_top);
    let beside = width - 14.0;
    let (right, left) = (row.0 + beside, list.0 + LIST_EDGE - beside);
    let flips = room.is_some_and(|(w, _)| right + width > w && left >= 0.0);
    let (x, y) = within((if flips { left } else { right }, row.1 - 6.0), (width, height), room);
    (x - row.0, y - row.1)
}

/// What keeps a menu of `rows`, `field` px of it over them, in a room `down`
/// px tall when it's longer: it scrolls. One with a submenu doesn't: that
/// flies out of its list's box.
fn scrolls(rows: &[MenuRow], field: f64, down: Option<f64>) -> String {
    let flat = rows.iter().all(|row| !matches!(row, MenuRow::Submenu { .. }));
    let short = down.filter(|down| flat && field + list_height(rows) > *down);
    short.map_or_else(String::new, |down| format!("max-height:{down}px; overflow-y:auto;"))
}

/// A list's box: the menu's and each submenu's.
const LIST_STYLE: &str = "box-sizing:border-box; padding:5px; outline:none; border-radius:9px; background:#1d1e22; border:1px solid #34363c; \
                          box-shadow:0 10px 28px rgba(0,0,0,0.45); font-family:-apple-system, 'SF Pro Text', system-ui, sans-serif; font-size:13px;";

/// Every press in the window, counted by its root as it bubbles there, for
/// a [`Menu`] to shut on one outside it: its own layer reaches only as far as
/// the panel it's drawn in. (No fixed box instead: over a list in a layer of
/// its own it takes the list's presses under Blitz.)
#[derive(Clone, Copy, PartialEq)]
pub struct WindowPresses(pub Signal<u64>);

/// Gives the window its keys back: a [`Menu`] takes them as it opens, and
/// one gone with the focus would leave every key going nowhere until the
/// next click.
#[derive(Clone, Copy, PartialEq)]
pub struct WindowKeys(pub Callback<()>);

/// The menu: `rows` in a list `width` wide at `left`, `top` (px, in the
/// layer it's drawn in). `on_pick` is told a picked row's index (in
/// [`flatten`]'s count), then `on_close`; a press outside or Escape tells
/// `on_close` alone.
///
/// `finds` are more choices, items under headings, seen only as typing finds
/// them: a pick of one is numbered on from the last of `rows`. A menu that
/// has them is always drawn, as the platform's own has nowhere to type.
///
/// `on_press` is told of every press on a menu that's drawn, on its list or
/// on the layer round it, before the menu does anything about it.
#[component]
pub fn Menu(
    rows: Vec<MenuRow>,
    left: f64,
    top: f64,
    #[props(default = 260.0)] width: f64,
    /// The width and height of the layer it's drawn in, when that cuts off
    /// what's past it: every list is kept whole inside.
    #[props(default)]
    room: Option<(f64, f64)>,
    #[props(default)] finds: Vec<MenuRow>,
    /// What the line to type in says while nothing is.
    #[props(default = "Type to find".to_owned())]
    find_hint: String,
    #[props(default)] on_press: Option<EventHandler<MouseEvent>>,
    on_pick: EventHandler<usize>,
    on_close: EventHandler<()>,
) -> Element {
    crate::use_on_top(on_close);
    let searches = !finds.is_empty();
    let native = try_use_context::<NativeMenus>().filter(|_| !searches);
    // A press anywhere in the window since it opened, but on it: shut.
    let presses = try_use_context::<WindowPresses>();
    let opened = use_hook(|| presses.map(|presses| *presses.0.peek()));
    use_effect(move || {
        if presses.map(|presses| (presses.0)()) != opened {
            on_close.call(());
        }
    });
    let keys_home = try_use_context::<WindowKeys>();
    use_drop(move || {
        if let Some(home) = keys_home {
            home.0.call(());
        }
    });
    // The platform's own, while it says it can: measured where it drops
    // (the window's points), then handed its rows.
    let mut drawn = use_signal(|| native.is_none());
    let mut lit = use_signal(|| None::<usize>);
    let mut open = use_signal(Vec::<usize>::new);
    let asked = use_signal(String::new);
    // The list on screen, till it has taken the focus back.
    let mut list = use_signal(|| None::<Rc<MountedData>>);
    if !drawn() {
        let native = native.clone();
        let asked = rows.clone();
        return rsx! {
            div {
                "data-menu-native": "",
                style: "position:absolute; left:{left}px; top:{top}px; width:0; height:0;",
                onmounted: move |event| {
                    let (native, asked) = (native.clone(), asked.clone());
                    async move {
                        let Some(native) = native else { return };
                        let Ok(rect) = event.data().get_client_rect().await else {
                            drawn.set(true);
                            return;
                        };
                        // Told later, from the platform's loop: back in this
                        // window's runtime.
                        let runtime = dioxus::dioxus_vdom::Runtime::current();
                        let told: Box<dyn FnOnce(Option<usize>)> = Box::new(move |picked| {
                            runtime.in_scope(ScopeId::ROOT, || {
                                if let Some(n) = picked {
                                    on_pick.call(n);
                                }
                                on_close.call(());
                            });
                        });
                        if !(native.0)(asked, (rect.origin.x, rect.origin.y), told) {
                            drawn.set(true);
                        }
                    }
                },
            }
        };
    }
    // Where it goes is by the longest it gets, whatever is typed: the line
    // stays under the eyes as the list below it changes, and none of what's
    // found is past the room's foot.
    let field = if searches { FIND } else { 0.0 };
    let (left, top) = within((left, top), (width, field + tallest(&rows, &finds)), room);
    let all = flatten(&rows).len();
    let searching = !asked().trim().is_empty();
    let (rows, at) = if searching {
        let found = found(&finds, &asked(), MOST);
        (found.rows, Some(found.at))
    } else {
        (rows, None)
    };
    let pick = {
        let rows = rows.clone();
        move |n: usize| {
            if flatten(&rows).get(n).is_some_and(|(row, _)| row.pickable()) {
                on_pick.call(at.as_ref().map_or(n, |at| all + at[n]));
                on_close.call(());
            }
        }
    };
    let keys = {
        let rows = rows.clone();
        let pick = pick.clone();
        move |event: KeyboardEvent| {
            let now = *lit.peek();
            let held = event.modifiers();
            let shortcut = held.ctrl() || held.meta() || held.alt();
            let menu = (lit, open, asked);
            let find = |now: String| {
                let (mut lit, mut open, mut asked) = menu;
                let first = found(&finds, &now, MOST).rows;
                lit.set(next_row(&first, None, true).filter(|_| !now.trim().is_empty()));
                open.set(Vec::new());
                asked.set(now);
            };
            let is_submenu = |n: usize| matches!(flatten(&rows).get(n), Some((MenuRow::Submenu { .. }, _)));
            let mut enter = |n: usize| {
                let mut path = path_to(&rows, n);
                path.push(n);
                open.set(path);
                lit.set(first_inside(&rows, n));
            };
            match event.key().to_string().as_str() {
                "ArrowDown" => lit.set(next_row(&rows, now, true)),
                "ArrowUp" => lit.set(next_row(&rows, now, false)),
                "ArrowRight" => {
                    if let Some(n) = now.filter(|n| is_submenu(*n)) {
                        enter(n);
                    }
                }
                "ArrowLeft" => {
                    if let Some(parent) = now.and_then(|n| path_to(&rows, n).last().copied()) {
                        open.set(path_to(&rows, parent));
                        lit.set(Some(parent));
                    }
                }
                "Enter" => match now {
                    Some(n) if is_submenu(n) => enter(n),
                    Some(n) => pick(n),
                    None => {}
                },
                "Escape" if !asked.peek().is_empty() => find(String::new()),
                "Escape" => on_close.call(()),
                key => {
                    let now = asked.peek().clone();
                    if !keeps(&now, key, shortcut) {
                        return;
                    }
                    if let Some(spelt) = typed(&now, key, shortcut).filter(|_| searches) {
                        find(spelt);
                    }
                }
            }
            event.prevent_default();
            event.stop_propagation();
        }
    };
    let pick = EventHandler::new(pick);
    let long = scrolls(&rows, field, room.map(|(_, down)| down));
    rsx! {
        document::Style {
            r#"
                .fts-menu-item {{ color: #e5e7eb; }}
                .fts-menu-item:hover, .fts-menu-item[data-lit="true"] {{ background: #2f6fea; color: #ffffff; }}
                .fts-menu-item:hover .fts-menu-check svg, .fts-menu-item[data-lit="true"] .fts-menu-check svg {{ stroke: #ffffff; }}
                .fts-menu-item[data-enabled="false"] {{ color: #5d6169; background: transparent; }}
            "#
        }
        // The press outside the list shuts it: here over what the list is
        // in, and anywhere else in the window by its root ([`WindowPresses`]).
        div {
            "data-menu-shade": "",
            style: "position:absolute; inset:0; z-index:58;",
            onmousedown: move |event| {
                if let Some(told) = on_press {
                    told.call(event);
                }
                on_close.call(());
            },
        }
        div {
            "data-menu": "",
            tabindex: "0",
            onmounted: move |event| {
                list.set(Some(event.data()));
                // Focused as it opens: the keys are the menu's.
                async move {
                    let _ = event.data().set_focus(true).await;
                }
            },
            // Opened by a press, it's there before the button is let go, and
            // a surface that draws itself (the mixer) takes the focus at
            // that release: taken back, once.
            onblur: move |_| async move {
                if let Some(list) = list.take() {
                    let _ = list.set_focus(true).await;
                }
            },
            onkeydown: keys,
            onmousedown: move |event| {
                event.stop_propagation();
                if let Some(told) = on_press {
                    told.call(event);
                }
            },
            style: "position:absolute; left:{left}px; top:{top}px; z-index:59; width:{width}px; {LIST_STYLE} {long}",
            if searches {
                div {
                    "data-menu-find": "{asked}",
                    style: "box-sizing:border-box; height:{FIND}px; display:flex; align-items:center; gap:4px; padding:0 10px 4px 6px; border-bottom:1px solid #34363c;",
                    svg {
                        width: "16",
                        height: "12",
                        view_box: "0 0 16 12",
                        fill: "none",
                        stroke: "#8b9099",
                        stroke_width: "1.4",
                        style: "flex:none;",
                        circle { cx: "7", cy: "5", r: "3.6" }
                        line { x1: "9.8", y1: "7.8", x2: "12.6", y2: "10.6" }
                    }
                    if asked().is_empty() {
                        span { style: "flex:1 1 auto; min-width:0; white-space:nowrap; overflow:hidden; color:#6b7079;", "{find_hint}" }
                    } else {
                        span { style: "flex:none; max-width:{width - 44.0}px; white-space:pre; overflow:hidden; color:#e5e7eb;", "{asked}" }
                        span { style: "flex:none; width:1px; height:15px; background:#2f6fea;" }
                    }
                }
            }
            if searching && rows.is_empty() {
                div { "data-menu-nothing": "", style: "height:24px; line-height:24px; padding:0 10px 0 26px; color:#5d6169;", "Nothing called that" }
            }
            MenuList { rows, first: 0, chain: Vec::new(), width, at: (left, top + field), room, lit, open, pick }
        }
    }
}

/// One list's rows, the first numbered `first`; `chain` the submenus open
/// down to it; `at` where the list is in its layer. A submenu row draws its
/// own rows beside it while it's open.
#[component]
fn MenuList(
    rows: Vec<MenuRow>,
    first: usize,
    chain: Vec<usize>,
    width: f64,
    at: (f64, f64),
    room: Option<(f64, f64)>,
    lit: Signal<Option<usize>>,
    open: Signal<Vec<usize>>,
    pick: EventHandler<usize>,
) -> Element {
    let mut lit = lit;
    let mut open = open;
    let (mut next, mut down) = (first, LIST_EDGE);
    let numbered: Vec<(usize, f64, MenuRow)> = rows
        .into_iter()
        .map(|row| {
            let (n, top) = (next, down);
            next += row.count();
            down += row_height(&row);
            (n, top, row)
        })
        .collect();
    rsx! {
        for (n, row_top, row) in numbered {
            {
                let chain = chain.clone();
                // The pointer on a row: what's open is the way to it (and
                // it, a submenu).
                let mut hovered = {
                    let chain = chain.clone();
                    move |submenu: bool| {
                        let mut path = chain.clone();
                        if submenu {
                            path.push(n);
                        }
                        if *open.peek() != path {
                            open.set(path);
                        }
                    }
                };
                let dot = if let MenuRow::Dotted { colour, .. } = &row { Some(*colour) } else { None };
                let choice = {
                    let mut hovered = hovered.clone();
                    move |label: String, checked: bool, enabled: bool| rsx! {
                        div {
                            // Dim inline too: a host that loads no stylesheet still shows it can't be picked.
                            key: "{n}",
                            class: "fts-menu-item",
                            "data-menu-item": "{label}",
                            "data-lit": "{lit() == Some(n)}",
                            "data-enabled": "{enabled}",
                            style: "height:24px; display:flex; align-items:center; gap:4px; padding:0 10px 0 6px; border-radius:5px; cursor:default; {DIM[usize::from(!enabled)]}",
                            onmouseenter: move |_| {
                                hovered(false);
                                if enabled {
                                    lit.set(Some(n));
                                }
                            },
                            onclick: move |event| {
                                event.stop_propagation();
                                pick.call(n);
                            },
                            span { class: "fts-menu-check", style: "flex:none; width:16px; display:flex; justify-content:center; align-items:center;",
                                if checked {
                                    // The kit check path, independent of the platform's font fallback.
                                    svg {
                                        "data-menu-check": "{label}",
                                        "aria-hidden": "true",
                                        width:"13", height:"13", view_box:"0 0 24 24",
                                        style:"flex:none; width:13px; height:13px; pointer-events:none;",
                                        fill:"none", stroke:"#e5e7eb", stroke_width:"2.6",
                                        stroke_linecap:"round", stroke_linejoin:"round",
                                        path { d:"M20 6 9 17l-5-5" }
                                    }
                                }
                            }
                            if let Some(colour) = dot {
                                span { style: "flex:none; width:7px; height:7px; margin-right:4px; border-radius:4px; background:{colour};" }
                            }
                            span { style: "flex:1 1 auto; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{label}" }
                        }
                    }
                };
                match row {
                    MenuRow::Heading(label) => rsx! {
                        div { key: "{n}", style: "padding:7px 10px 3px 26px; font-size:11px; font-weight:600; color:#6b7079;", "{label}" }
                    },
                    MenuRow::Separator => rsx! {
                        div { key: "{n}", style: "height:1px; margin:5px 6px; background:#34363c;" }
                    },
                    MenuRow::Info { label, value } => rsx! {
                        div { key: "{n}", "data-menu-info": "{label}", style: "height:22px; display:flex; align-items:center; gap:8px; padding:0 10px 0 26px; color:#e5e7eb;",
                            span { style: "flex:none; min-width:64px; white-space:nowrap; color:#8b9099;", "{label}" }
                            span { style: "flex:1 1 auto; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; font-variant-numeric:tabular-nums;", "{value}" }
                        }
                    },
                    MenuRow::Dotted { label, checked, .. } => choice(label, checked, true),
                    MenuRow::Item { label, checked, enabled } => choice(label, checked, enabled),
                    MenuRow::Submenu { label, rows } => {
                        let shown = open().contains(&n);
                        let mut clicked = hovered.clone();
                        let mut inner = chain.clone();
                        inner.push(n);
                        let checked = rows_checked(&rows);
                        let (flyout_left, flyout_top) = flyout(at, row_top, (width, list_height(&rows)), room);
                        let inside_at = (at.0 + LIST_EDGE + flyout_left, at.1 + row_top + flyout_top);
                        rsx! {
                            div {
                                key: "{n}",
                                class: "fts-menu-item",
                                "data-menu-submenu": "{label}",
                                "data-lit": "{lit() == Some(n) || shown}",
                                "data-open": "{shown}",
                                style: "position:relative; height:24px; display:flex; align-items:center; gap:4px; padding:0 10px 0 6px; border-radius:5px; cursor:default;",
                                onmouseenter: move |_| {
                                    hovered(true);
                                    lit.set(Some(n));
                                },
                                // A tap, or a list that came up under the
                                // pointer, never entered the row.
                                onclick: move |event| {
                                    event.stop_propagation();
                                    clicked(true);
                                    lit.set(Some(n));
                                },
                                span { class: "fts-menu-check", style: "flex:none; width:16px; text-align:center; font-size:11px; color:#e5e7eb;", if checked { "•" } }
                                span { style: "flex:1 1 auto; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{label}" }
                                span { style: "flex:none; font-size:10px;", "▸" }
                                if shown {
                                    div {
                                        "data-menu-flyout": "{label}",
                                        // The pointer on its rows isn't on the row it hangs from.
                                        onmouseenter: move |event| event.stop_propagation(),
                                        style: "position:absolute; left:{flyout_left}px; top:{flyout_top}px; z-index:60; width:{width}px; {LIST_STYLE}",
                                        MenuList { rows, first: n + 1, chain: inner, width, at: inside_at, room, lit, open, pick }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_and_its_flyouts_are_kept_whole_in_their_room() {
        let size = (200.0, 150.0);
        assert_eq!(
            within((700.0, 500.0), size, None),
            (700.0, 500.0),
            "no room said: where it was asked for"
        );
        assert_eq!(
            within((700.0, 500.0), size, Some((800.0, 600.0))),
            (600.0, 450.0),
            "moved left and up"
        );
        assert_eq!(
            within((10.0, 20.0), size, Some((100.0, 100.0))),
            (0.0, 0.0),
            "never past the top left"
        );
        // Beside its row, on the right; on the left where there's no room; up
        // from the foot. Told from the row it hangs from.
        let room = Some((800.0, 600.0));
        assert_eq!(flyout((100.0, 50.0), 30.0, size, room), (186.0, -6.0));
        assert_eq!(flyout((590.0, 50.0), 30.0, size, room), (-186.0, -6.0));
        assert_eq!(
            flyout((410.0, 50.0), 30.0, size, room),
            (-186.0, -6.0),
            "a few pixels short on the right is no room"
        );
        assert_eq!(flyout((100.0, 450.0), 100.0, size, room), (186.0, -100.0), "its foot at the room's");
        assert_eq!(flyout((590.0, 50.0), 30.0, size, None), (186.0, -6.0));
        // Neither side has room: over its own list, whole all the same.
        assert_eq!(flyout((100.0, 50.0), 6.0, size, Some((350.0, 600.0))), (44.0, -6.0));
    }

    #[test]
    fn a_list_longer_than_its_room_scrolls_unless_something_flies_out_of_it() {
        let ten = vec![MenuRow::item("one", false); 10];
        assert_eq!(scrolls(&ten, 0.0, Some(300.0)), "", "it has room");
        assert_eq!(scrolls(&ten, 0.0, None), "");
        assert!(scrolls(&ten, 0.0, Some(200.0)).contains("max-height:200px"));
        assert!(!scrolls(&ten, FIND, Some(260.0)).is_empty(), "the line to type in takes room too");
        let flies = [ten.clone(), vec![MenuRow::submenu("more", ten)]].concat();
        assert_eq!(scrolls(&flies, 0.0, Some(200.0)), "");
    }

    /// Low in the window the found rows ran off its foot: the menu was put
    /// where its own few rows fit.
    #[test]
    fn a_menu_has_room_for_what_typing_finds() {
        let few = [MenuRow::item("Master", true)];
        let many = |heading: &str| {
            let named = (1..=30).map(|n| MenuRow::item(&format!("Verb {n}"), false));
            std::iter::once(MenuRow::Heading(heading.into())).chain(named).collect::<Vec<_>>()
        };
        let finds = [many("Send to"), many("Goes to")].concat();
        let shown = list_height(&found(&finds, "verb", MOST).rows);
        assert_eq!(tallest(&few, &finds), shown);
        assert!(FIND + shown <= 300.0, "whole in a mixer 300 tall: {shown}");
        assert_eq!(tallest(&few, &[]), list_height(&few), "nothing to find");
        assert_eq!(tallest(&finds, &finds), list_height(&finds), "its own rows are more");
    }

    #[test]
    fn the_keys_move_through_the_pickable_rows_and_round() {
        let rows = vec![
            MenuRow::Heading("Show".into()),
            MenuRow::item("Bars", true),
            MenuRow::Item {
                label: "Off".into(),
                checked: false,
                enabled: false,
            },
            MenuRow::Separator,
            MenuRow::item("Time", false),
        ];
        assert_eq!(next_row(&rows, None, true), Some(1), "down from none: the first that can be picked");
        assert_eq!(next_row(&rows, Some(1), true), Some(4), "past the dim one and the line");
        assert_eq!(next_row(&rows, Some(4), true), Some(1), "round to the first");
        assert_eq!(next_row(&rows, None, false), Some(4), "up from none: the last");
        assert_eq!(next_row(&[MenuRow::Heading("x".into())], None, true), None, "nothing to pick");
    }

    fn nested() -> Vec<MenuRow> {
        vec![
            MenuRow::item("No input", false),
            MenuRow::submenu(
                "MIDI",
                vec![
                    MenuRow::submenu("Keys", vec![MenuRow::item("All channels", false), MenuRow::item("Channel 1", true)]),
                    MenuRow::item("Pads", false),
                ],
            ),
            MenuRow::item("Off", false),
        ]
    }

    #[test]
    fn a_submenu_s_rows_are_numbered_straight_after_it() {
        let rows = nested();
        let labels: Vec<String> = flatten(&rows)
            .iter()
            .map(|(row, parent)| match row {
                MenuRow::Item { label, .. } | MenuRow::Submenu { label, .. } => format!("{label}<{parent:?}"),
                MenuRow::Heading(_) | MenuRow::Separator | MenuRow::Info { .. } | MenuRow::Dotted { .. } => String::new(),
            })
            .collect();
        assert_eq!(
            labels,
            [
                "No input<None",
                "MIDI<None",
                "Keys<Some(1)",
                "All channels<Some(2)",
                "Channel 1<Some(2)",
                "Pads<Some(1)",
                "Off<None"
            ]
        );
        assert_eq!(path_to(&rows, 4), [1, 2], "Channel 1 is inside MIDI, then Keys");
        assert_eq!(path_to(&rows, 6), Vec::<usize>::new());
        assert!(rows_checked(&rows[1..2]), "the way to the tick is marked");
        assert!(!rows_checked(&rows[2..]));
    }

    #[test]
    fn the_keys_move_within_one_list_and_into_a_submenu() {
        let rows = nested();
        assert_eq!(next_row(&rows, None, true), Some(0));
        assert_eq!(next_row(&rows, Some(0), true), Some(1), "a submenu is stopped on");
        assert_eq!(next_row(&rows, Some(1), true), Some(6), "past its rows: they're another list");
        assert_eq!(first_inside(&rows, 1), Some(2));
        assert_eq!(next_row(&rows, Some(2), true), Some(5), "within MIDI's own rows");
        assert_eq!(next_row(&rows, Some(3), false), Some(4), "round within Keys'");
    }
}
