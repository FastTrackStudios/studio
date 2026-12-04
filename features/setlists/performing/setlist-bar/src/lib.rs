//! The setlist bar: old Studio's song tabs across the window's top
//! (`kit/panels/src/shell.rs` `SongTabs` at `6985ad98f`), the whole set
//! one glance. A tab a song in the set's order sharing the width, the song
//! loaded raised; each with its song's colour, its title, and along its
//! foot its sections, filled as far as the set has got through it (the
//! playhead in the song loaded, where it was left in the others). A press
//! on a tab loads that song; the arrows either side step to the song
//! before or after. What a press does is the setlist contract's own
//! action ([`model::press`], [`model::step`]), handed to `on_perform`, so a
//! key, the menu and a script do the same by name.
//!
//! Drawn from the look's Frame pages (`setlist.bar`, `setlist.song`,
//! `setlist.step`; FTS's in `themes/console/setlist.frame`): a pack
//! restyles the bar, and the view only hands each page its fields and
//! paints a song's sections into its `%sections` slot.
//!
//! **What moved, and why.** Old Studio's tab drew a progress line along
//! its foot; here the line is the song's sections (old Studio showed a
//! song's sections only in the navigator, for the song playing), so each
//! song's shape reads at a glance. Old Studio's colour picker on the dot,
//! its pending tabs and the peers' dots aren't here: songs aren't
//! recoloured from the bar yet, there's no loading in the background, and
//! who is in which song isn't in the session yet.

pub mod model;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::rc::Rc;

use dioxus::prelude::*;
use kurbo::{Rect, Shape as _};
use peniko::{Brush, Fill};
use project::ProjectState;
use setlist::{EntryId, PerformAction};
use theme::pages::{Canvas, SlotAt, Values};
use theme_widget::{Page, Slots};

use model::{Outline, Set, Tab};

/// The bar's height, logical pixels: old Studio's top bar's tab row.
pub const HEIGHT: f64 = 34.0;
/// An arrow's width.
const STEP: f64 = 40.0;
/// Where a tab's dot is, when it has room; a narrow tab keeps it in view.
const DOT_X: f64 = 12.0;
const DOT_X_NARROW: f64 = 5.0;

/// What the pointer is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Over {
    Song(EntryId),
    Step { forward: bool },
    Switcher,
    Row(usize),
}

/// The page names.
pub const BAR: &str = "setlist.bar";
pub const SONG: &str = "setlist.song";
pub const STEP_PAGE: &str = "setlist.step";
pub const SWITCHER: &str = "setlist.switcher";
pub const MENU_ROW: &str = "setlist.menu.row";

/// The switcher's width, and a row of its menu.
const SWITCHER_WIDTH: f64 = 220.0;
const ROW: (f64, f64) = (300.0, 30.0);

/// What the switcher's page binds.
pub fn switcher_values(name: &str, open: bool, hover: bool) -> Values {
    Values::new().text("setlist.name", name).flag("button.on", open).flag("button.hover", hover)
}

/// What a row of the switcher's menu binds.
pub fn row_values(listed: &model::Listed, hover: bool) -> Values {
    Values::new().text("setlist.name", &listed.name).flag("setlist.open", listed.open).flag("setlist.shown", listed.shown).flag("button.hover", hover)
}

/// A colour as the look's.
fn colour(rgb: u32) -> theme::Color {
    theme::Color::rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// What a tab's page binds.
pub fn tab_values(tab: &Tab, narrow: bool, hover: bool) -> Values {
    Values::new()
        .text("song.title", &tab.title)
        .color("song.color", colour(tab.colour))
        .flag("song.current", tab.current)
        .flag("song.here", tab.here)
        .flag("song.divider", tab.divider)
        .num("song.dot_x", if narrow { DOT_X_NARROW } else { DOT_X })
        .flag("button.hover", hover)
}

/// What an arrow's page binds.
pub fn step_values(forward: bool, enabled: bool, hover: bool) -> Values {
    Values::new().text("button.label", if forward { "›" } else { "‹" }).flag("button.enabled", enabled).flag("button.hover", hover)
}

/// A tab's sections painted into its `%sections` slot: a faint ground the
/// width of the song, each section in its colour (faint ahead, full where
/// the set has got to); a song with no sections, its own colour (the slot's
/// ink) filled to its progress, as old Studio's line.
pub fn paint_sections(canvas: &mut dyn Canvas, slot: &SlotAt<'_>, sections: &[(f64, f64, u32)], progress: f64) {
    let r = slot.rect;
    let fill = |canvas: &mut dyn Canvas, from: f64, to: f64, color: peniko::Color| {
        if to > from {
            let shape = Rect::new(r.x0 + from * r.width(), r.y0, r.x0 + to * r.width(), r.y1).to_path(0.1);
            canvas.fill(slot.at, Fill::NonZero, &Brush::Solid(color), None, &shape);
        }
    };
    fill(canvas, 0.0, 1.0, peniko::Color::from_rgba8(255, 255, 255, 20));
    if sections.is_empty() {
        fill(canvas, 0.0, progress, slot.ink);
        return;
    }
    for &(from, to, rgb) in sections {
        let color = peniko::Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
        // A hairline between sections: each drawn a little short.
        let gap = 1.0 / r.width().max(1.0);
        let to = (to - gap).max(from);
        fill(canvas, from, to, color.multiply_alpha(0.3));
        fill(canvas, from, to.min(progress), color);
    }
}

/// The bar. `setlists` is the library's, for the switcher at its left
/// (which open, which shown); `set` is the one shown (no setlist open: the
/// bar takes no room),
/// `outlines` each song's as its session was read, `project` the song
/// loaded (its outline read again only when it changes), `playhead` where
/// it plays, `left_at` where each other song was left. `width` is the
/// window's, logical pixels: how many tabs fit. A press hands its action
/// to `on_perform`.
#[component]
pub fn SetlistBar(
    setlists: Signal<Vec<model::Listed>>,
    set: Signal<Set>,
    outlines: Signal<BTreeMap<EntryId, Outline>>,
    project: Signal<ProjectState>,
    playhead: Signal<f32>,
    left_at: Signal<BTreeMap<EntryId, f64>>,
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
    let shown_name = setlists.read().iter().find(|listed| listed.shown).map(|listed| listed.name.clone());
    let Some(shown_name) = shown_name else {
        return rsx! {};
    };
    let ink = theme::pages::paint_of(look.chrome.text);
    // As many as fit beside the switcher, round the song loaded.
    let all = tabs.read();
    let at = all.iter().position(|tab| tab.current).unwrap_or(0);
    let tabs: Vec<Tab> = all[model::shown(all.len(), at, model::max_shown(width - SWITCHER_WIDTH))].to_vec();
    let narrow = tabs.len() > 5;
    let (back, forward) = { let set = set.read(); (model::can_step(&set, false), model::can_step(&set, true)) };
    let arrow = |go: bool, enabled: bool| {
        let lit = hover() == Some(Over::Step { forward: go });
        rsx! {
            div {
                "data-setlist-step": if go { "next" } else { "previous" },
                style: "position:relative; flex:none; width:{STEP}px; height:100%; cursor:pointer;",
                onmouseenter: move |_| hover.set(Some(Over::Step { forward: go })),
                onmouseleave: move |_| hover.set(None),
                onclick: move |_| {
                    if let Some(action) = model::step(&set.peek(), go) {
                        on_perform.call(action);
                    }
                },
                Page {
                    pages: look.pages.clone(),
                    role: STEP_PAGE.to_owned(),
                    values: step_values(go, enabled, lit),
                    ink,
                    style: "position:absolute; inset:0;",
                }
            }
        }
    };
    let listed = setlists.read().clone();
    rsx! {
        div {
            "data-setlist-bar": "",
            style: "position:relative; flex:none; height:{HEIGHT}px; display:flex; align-items:stretch; z-index:40;",
            Page { pages: look.pages.clone(), role: BAR.to_owned(), values: Values::new(), ink, style: "position:absolute; inset:0;" }
            div {
                "data-setlist-switcher": "",
                title: "The setlists: switch to one, open another, close this one",
                style: "position:relative; flex:none; width:{SWITCHER_WIDTH}px; height:100%; cursor:pointer;",
                onmouseenter: move |_| hover.set(Some(Over::Switcher)),
                onmouseleave: move |_| hover.set(None),
                onclick: move |_| menu.toggle(),
                Page {
                    pages: look.pages.clone(),
                    role: SWITCHER.to_owned(),
                    values: switcher_values(&shown_name, menu(), hover() == Some(Over::Switcher)),
                    ink,
                    style: "position:absolute; inset:0;",
                }
            }
            if menu() {
                div {
                    "data-setlist-menu": "",
                    style: "position:absolute; left:0; top:{HEIGHT}px; width:{ROW.0}px; display:flex; flex-direction:column; \
                            box-shadow:0 8px 24px rgba(0,0,0,0.5); z-index:41;",
                    for (index, listed) in listed.into_iter().enumerate() {
                        div {
                            key: "{listed.id.0}",
                            "data-setlist": "{listed.id.0}",
                            style: "position:relative; flex:none; height:{ROW.1}px;",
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
                            Page {
                                pages: look.pages.clone(),
                                role: MENU_ROW.to_owned(),
                                values: row_values(&listed, hover() == Some(Over::Row(index))),
                                ink,
                                style: "position:absolute; inset:0;",
                            }
                        }
                    }
                }
            }
            {arrow(false, back)}
            for tab in tabs.into_iter() {
                {
                    let entry = tab.entry;
                    let lit = hover() == Some(Over::Song(entry));
                    // Repainted only when what it shows changes: progress to a thousandth.
                    let name = format!("{}:{}:{:?}", entry.0, (tab.progress * 1000.0).round(), tab.sections.len());
                    let (sections, progress) = (Rc::new(tab.sections.clone()), tab.progress);
                    let slots = Slots { name, paint: Rc::new(move |canvas: &mut dyn Canvas, slot: &SlotAt<'_>| paint_sections(canvas, slot, &sections, progress)) };
                    rsx! {
                        div {
                            key: "{entry.0}",
                            "data-setlist-song": "{entry.0}",
                            "data-current": if tab.current { "true" } else { "false" },
                            title: "{tab.title}",
                            style: "position:relative; flex:1 1 0; min-width:24px; height:100%; cursor:pointer;",
                            onmouseenter: move |_| hover.set(Some(Over::Song(entry))),
                            onmouseleave: move |_| hover.set(None),
                            onclick: move |_| {
                                if let Some(action) = model::press(&set.peek(), entry) {
                                    on_perform.call(action);
                                }
                            },
                            Page {
                                pages: look.pages.clone(),
                                role: SONG.to_owned(),
                                values: tab_values(&tab, narrow, lit),
                                ink,
                                slots,
                                style: "position:absolute; inset:0;",
                            }
                        }
                    }
                }
            }
            {arrow(true, forward)}
        }
    }
}
