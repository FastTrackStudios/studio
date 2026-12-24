//! The setlist in the window's title bar, and its navigator: old Studio's
//! top bar (`kit/panels/src/shell.rs` `TopBar` and `SongTabs`,
//! `navigator.rs` at `6985ad98f`), which app-shell drew inside its own
//! title bar, to the right of the window's buttons (`use_top_bar_span`,
//! the bar's centre: `apps/studio/src/session.rs` `SetBar`).
//!
//! [`SetlistTitle`], left to right as old Studio's bar: the navigator's
//! switch (48 px), a hairline, the setlist switcher (new: the setlists
//! open, the library's others, close the one shown), the song before
//! (40 px), the set's songs as tabs sharing the width as Safari lays tabs
//! out (each its colour as a dot, its title, a 2 px line along its foot
//! filled as far as the set has got through it; the song loaded raised; a
//! hairline between two tabs neither raised; as many as fit at 110 px), the
//! song after, a hairline. Every empty part of it moves the window (the
//! title bar's), so nothing here takes a drag.
//!
//! [`Navigator`], the column the switch opens down the window's left
//! (300 px): every song a bar (50 px) filled as far as the set has got, the
//! song loaded opened into its sections (40 px, set in 12), each filled as
//! it plays, with the song's progress down the column's very edge (6 px).
//! A song pressed is loaded; a section pressed plays from its start.
//!
//! What a press does is the setlist contract's own action ([`model::press`],
//! [`model::step`], [`model::pick_setlist`], [`model::close_setlist`]),
//! handed to `on_perform`, so a key, the menu and a script do the same by
//! name; a section pressed hands its start to `on_seek`.
//!
//! Drawn from the look's Frame pages (`setlist.*`, FTS's in
//! `themes/console/setlist.frame`), so a theme restyles it; the colours old
//! Studio wrote are the theme's tokens (`BAR_BG` the surface, `RAISED` the
//! raised surface, `RULE` the border, `TEXT`/`DIM` the text).
//!
//! **Not carried from old Studio's bar:** recolouring a song from its dot
//! (songs aren't recoloured from the bar yet), tabs for songs still
//! loading (nothing loads in the background), the peers' dots (who is in
//! which song isn't in the session), Save and the checkpoints and the
//! badges at the bar's right (the rewrite has them elsewhere).

pub mod model;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use dioxus::prelude::*;
use project::ProjectState;
use setlist::{EntryId, PerformAction};
use theme::pages::Values;
use theme_widget::Page;

use model::{Outline, Set, Tab};

/// The bar's height when the window draws it as a row of its own (no
/// title bar of the shell's to sit in): old Studio's `BAR_H`.
pub const HEIGHT: f64 = 40.0;
/// The navigator's switch, an arrow, the switcher, the column, logical px.
const SWITCH: f64 = 48.0;
const STEP: f64 = 40.0;
pub const NAVIGATOR_WIDTH: f64 = 300.0;
/// A tab's padding either side: 12, a crowded bar's 4 (old Studio's).
const PAD: f64 = 12.0;
const PAD_NARROW: f64 = 4.0;
/// A row of the switcher's menu.
const ROW: (f64, f64) = (300.0, 30.0);
/// The navigator's song and section bars, and how far a section is set in.
const NAV_SONG: f64 = 50.0;
const NAV_SECTION: f64 = 40.0;
const NAV_INDENT: f64 = 12.0;
const NAV_EDGE: f64 = 6.0;

/// The page names.
pub const BAR: &str = "setlist.bar";
pub const SONG: &str = "setlist.song";
pub const STEP_PAGE: &str = "setlist.step";
pub const SWITCHER: &str = "setlist.switcher";
pub const MENU_ROW: &str = "setlist.menu.row";
pub const NAVIGATOR_SWITCH: &str = "setlist.navigator";
pub const RULE: &str = "setlist.rule";
pub const NAV_BAR: &str = "setlist.nav.bar";
pub const NAV_EDGE_PAGE: &str = "setlist.nav.edge";

/// What the pointer is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Over {
    Switcher,
    Row(usize),
}

/// A colour as the look's.
fn colour(rgb: u32) -> theme::Color {
    theme::Color::rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// What a tab's page binds: its title (the page measures it and centres
/// the dot and the title together), its padding (12; 4 in a set of more
/// than five: old Studio's).
pub fn tab_values(tab: &Tab, narrow: bool) -> Values {
    Values::new()
        .text("song.title", &tab.title)
        .color("song.color", colour(tab.colour))
        .flag("song.current", tab.current)
        .flag("song.here", tab.here)
        .flag("song.divider", tab.divider)
        .num("song.pad", if narrow { PAD_NARROW } else { PAD })
        .num("song.progress", tab.progress)
}

/// What an arrow's page binds.
pub fn step_values(forward: bool, enabled: bool) -> Values {
    Values::new().flag("button.forward", forward).flag("button.enabled", enabled)
}

/// What the switcher's page binds.
pub fn switcher_values(name: &str, open: bool, hover: bool) -> Values {
    Values::new()
        .text("setlist.name", name)
        .flag("button.on", open)
        .flag("button.hover", hover)
}

/// What a row of the switcher's menu binds.
pub fn row_values(listed: &model::Listed, hover: bool) -> Values {
    Values::new()
        .text("setlist.name", &listed.name)
        .flag("setlist.open", listed.open)
        .flag("setlist.shown", listed.shown)
        .flag("button.hover", hover)
}

/// What a bar of the navigator binds.
pub fn nav_values(label: &str, rgb: u32, progress: f64, lit: bool) -> Values {
    Values::new()
        .text("nav.label", label)
        .color("nav.color", colour(rgb))
        .num("nav.progress", progress)
        .flag("nav.lit", lit)
}

/// The setlist's part of the title bar. `setlists` is the library's (which
/// open, which shown; none shown: nothing drawn), `set` the one shown,
/// `outlines` each song's, `project` the song loaded (its outline read
/// again only when it changes), `playhead` where it plays, `left_at` where
/// each other song was left, `navigator` whether the column is open (the
/// switch toggles it). `width` is the window's, logical px: how many tabs
/// fit. A press hands its action to `on_perform`.
#[component]
pub fn SetlistTitle(
    setlists: Signal<Vec<model::Listed>>,
    set: Signal<Set>,
    outlines: Signal<BTreeMap<EntryId, Outline>>,
    project: Signal<ProjectState>,
    playhead: Signal<f32>,
    left_at: Signal<BTreeMap<EntryId, f64>>,
    navigator: Signal<bool>,
    width: f64,
    on_perform: EventHandler<PerformAction>,
) -> Element {
    let look = theme::current::use_look();
    let current = use_memo(move || model::outline(&project.read()));
    let tabs = use_memo(move || {
        let at = f64::from(playhead());
        model::tabs(&set.read(), &outlines.read(), current.read().as_ref(), at, &left_at.read(), 0)
    });
    let mut hover = use_signal(|| None::<Over>);
    let mut menu = use_signal(|| false);
    let mut navigator = navigator;
    let shown_name = setlists.read().iter().find(|listed| listed.shown).map(|listed| listed.name.clone());
    let Some(shown_name) = shown_name else {
        return rsx! {};
    };
    let ink = theme::pages::paint_of(look.chrome.text);
    let all = tabs.read();
    let at = all.iter().position(|tab| tab.current).unwrap_or(0);
    // As many tabs as fit beside the bar's controls, the switcher narrower first.
    let (switcher, shown) = model::fit(width);
    let tabs: Vec<Tab> = all[model::shown(all.len(), at, shown)].to_vec();
    // A crowded bar keeps its dots in view (old Studio: more than five).
    let narrow = all.len() > 5;
    let room = tabs.len() * 24 + 6;
    let (back, forward) = {
        let set = set.read();
        (model::can_step(&set, false), model::can_step(&set, true))
    };
    let page = |role: &str, values: Values| {
        rsx! {
            Page { pages: look.pages.clone(), role: role.to_owned(), values, ink, style: "position:absolute; inset:0;" }
        }
    };
    let rule = || {
        rsx! {
            div { style: "position:relative; flex:none; width:1px; height:100%;", {page(RULE, Values::new())} }
        }
    };
    let arrow = |go: bool, enabled: bool| {
        rsx! {
            div {
                "data-setlist-step": if go { "next" } else { "previous" },
                title: if go { "The song after" } else { "The song before" },
                style: "position:relative; flex:none; width:{STEP}px; height:100%; cursor:pointer;",
                onmousedown: move |event| event.stop_propagation(),
                // Not a drag of the window (the bar around it is: `DragArea`).
                onpointerdown: move |event| event.stop_propagation(),
                onclick: move |_| {
                    // The set read, and let go, before the step is asked
                    // for: the switch it makes writes the set.
                    let action = model::step(&set.peek(), go);
                    if let Some(action) = action {
                        on_perform.call(action);
                    }
                },
                {page(STEP_PAGE, step_values(go, enabled))}
            }
        }
    };
    let listed = setlists.read().clone();
    rsx! {
        div {
            "data-setlist-bar": "",
            style: "position:relative; flex:1 1 0px; min-width:0; height:100%; display:flex; align-items:stretch; z-index:40;",
            {page(BAR, Values::new())}
            div {
                "data-setlist-navigator-switch": "",
                title: "The navigator: every song in the set, and the sections of the one playing",
                style: "position:relative; flex:none; width:{SWITCH}px; height:100%; cursor:pointer;",
                onmousedown: move |event| event.stop_propagation(),
                // Not a drag of the window (the bar around it is: `DragArea`).
                onpointerdown: move |event| event.stop_propagation(),
                onclick: move |_| navigator.toggle(),
                {page(NAVIGATOR_SWITCH, Values::new().flag("button.on", navigator()))}
            }
            {rule()}
            div {
                "data-setlist-switcher": "",
                title: "The setlists: switch to one, open another, close this one",
                style: "position:relative; flex:none; width:{switcher}px; height:100%; cursor:pointer;",
                onmousedown: move |event| event.stop_propagation(),
                // Not a drag of the window (the bar around it is: `DragArea`).
                onpointerdown: move |event| event.stop_propagation(),
                onmouseenter: move |_| hover.set(Some(Over::Switcher)),
                onmouseleave: move |_| hover.set(None),
                onclick: move |_| menu.toggle(),
                {page(SWITCHER, switcher_values(&shown_name, menu(), hover() == Some(Over::Switcher)))}
            }
            if menu() {
                div {
                    "data-setlist-menu": "",
                    style: "position:absolute; left:{SWITCH + 1.0}px; top:100%; width:{ROW.0}px; display:flex; flex-direction:column; \
                            box-shadow:0 8px 24px rgba(0,0,0,0.5); z-index:41;",
                    for (index, listed) in listed.into_iter().enumerate() {
                        div {
                            key: "{listed.id.0}",
                            "data-setlist": "{listed.id.0}",
                            style: "position:relative; flex:none; height:{ROW.1}px; cursor:pointer;",
                            onmousedown: move |event| event.stop_propagation(),
                            // Not a drag of the window (the bar around it is: `DragArea`).
                            onpointerdown: move |event| event.stop_propagation(),
                            onmouseenter: move |_| hover.set(Some(Over::Row(index))),
                            onmouseleave: move |_| hover.set(None),
                            onclick: {
                                let listed = listed.clone();
                                move |event: MouseEvent| {
                                    menu.set(false);
                                    // The × at the row's right closes the one shown.
                                    let at_close = event.element_coordinates().x > ROW.0 - 40.0;
                                    let action = if listed.shown && at_close { Some(model::close_setlist()) } else { model::pick_setlist(&listed) };
                                    if let Some(action) = action {
                                        on_perform.call(action);
                                    }
                                }
                            },
                            {page(MENU_ROW, row_values(&listed, hover() == Some(Over::Row(index))))}
                        }
                    }
                }
            }
            {rule()}
            {arrow(false, back)}
            div {
                style: "position:relative; flex:1 1 0px; min-width:{room}px; height:100%; display:flex; align-items:stretch;",
                for tab in tabs.into_iter() {
                    {
                        let entry = tab.entry;
                        rsx! {
                            div {
                                key: "{entry.0}",
                                "data-setlist-song": "{entry.0}",
                                "data-current": if tab.current { "true" } else { "false" },
                                title: "{tab.title}",
                                style: "position:relative; flex:1 1 0px; min-width:0; height:100%; cursor:pointer;",
                                onmousedown: move |event| event.stop_propagation(),
                                // Not a drag of the window (the bar around it is: `DragArea`).
                                onpointerdown: move |event| event.stop_propagation(),
                                onclick: move |_| {
                                    let action = model::press(&set.peek(), entry); // let go before the switch writes the set
                                    if let Some(action) = action {
                                        on_perform.call(action);
                                    }
                                },
                                {page(SONG, tab_values(&tab, narrow))}
                            }
                        }
                    }
                }
            }
            {arrow(true, forward)}
            {rule()}
        }
    }
}

/// The navigator, down the window's left while its switch is on: every
/// song a bar filled as far as the set has got, the one loaded opened into
/// its sections with its progress down the very edge. A song pressed hands
/// its action to `on_perform`; a section pressed, its start to `on_seek`.
#[component]
pub fn Navigator(
    set: Signal<Set>,
    outlines: Signal<BTreeMap<EntryId, Outline>>,
    project: Signal<ProjectState>,
    playhead: Signal<f32>,
    left_at: Signal<BTreeMap<EntryId, f64>>,
    navigator: Signal<bool>,
    on_perform: EventHandler<PerformAction>,
    on_seek: EventHandler<f64>,
) -> Element {
    let look = theme::current::use_look();
    let current = use_memo(move || model::outline(&project.read()));
    if !navigator() || set.read().songs.is_empty() {
        return rsx! {};
    }
    let rows = model::navigator(
        &set.read(),
        &outlines.read(),
        current.read().as_ref(),
        f64::from(playhead()),
        &left_at.read(),
    );
    let ink = theme::pages::paint_of(look.chrome.text);
    let ground = look.chrome.surface.css();
    let border = look.chrome.border.css();
    let page = |role: &str, values: Values| {
        rsx! {
            Page { pages: look.pages.clone(), role: role.to_owned(), values, ink, style: "position:absolute; inset:0;" }
        }
    };
    rsx! {
        div {
            "data-setlist-navigator": "",
            style: "position:relative; flex:none; width:{NAVIGATOR_WIDTH}px; height:100%; background:{ground}; border-right:1px solid {border}; \
                    box-sizing:border-box; overflow-y:auto; display:flex; flex-direction:column;",
            for song in rows {
                div {
                    key: "{song.entry.0}",
                    style: "flex:none; display:flex; align-items:stretch; border-bottom:1px solid {border};",
                    if song.open {
                        div { style: "position:relative; flex:none; width:{NAV_EDGE}px;", {page(NAV_EDGE_PAGE, nav_values("", song.colour, song.progress, true))} }
                    }
                    div {
                        style: "flex:1; min-width:0; display:flex; flex-direction:column; gap:1px;",
                        div {
                            "data-nav-song": "{song.entry.0}",
                            style: "position:relative; flex:none; height:{NAV_SONG}px; cursor:pointer;",
                            onclick: {
                                let entry = song.entry;
                                move |_| {
                                    let action = model::press(&set.peek(), entry); // let go before the switch writes the set
                                    if let Some(action) = action {
                                        on_perform.call(action);
                                    }
                                }
                            },
                            {page(NAV_BAR, nav_values(&song.title, song.colour, song.progress, song.open))}
                        }
                        for (n, section) in song.sections.into_iter().enumerate() {
                            div {
                                key: "{n}",
                                "data-nav-section": "{n}",
                                style: "position:relative; flex:none; height:{NAV_SECTION}px; margin-left:{NAV_INDENT}px; cursor:pointer;",
                                onclick: move |_| on_seek.call(section.start),
                                {page(NAV_BAR, nav_values(&section.name, section.colour, section.progress, section.lit))}
                            }
                        }
                    }
                }
            }
        }
    }
}
