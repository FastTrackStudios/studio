//! Every macro of a track, by phase.

use dioxus::prelude::*;
use effect_chains::Owner;
use macro_cells::{MacroCell, MacroCells, Size};
use macro_sets::{Cell, Page};
use signal::Phase;

use crate::hand::{Ground, drawn, use_hand};
use crate::{Host, Slot, use_page};

/// So many macros and no more are two wide columns, as the rig's page has
/// them; from there on they are four small ones.
const FEW: usize = 10;
/// The most small ones beside each other.
pub(crate) const ACROSS: usize = 4;
/// The most a tile is high, px, and what is over a phase's: its name.
const HIGH: usize = 68;
const NAME: usize = 18;

/// A phase as the page says it.
#[must_use]
pub fn phase_name(phase: Option<Phase>) -> &'static str {
    match phase {
        Some(Phase::Rescue) => "Rescue",
        Some(Phase::Tone) => "Tone",
        Some(Phase::Polish) => "Polish",
        Some(Phase::Relational) => "Relational",
        Some(Phase::Depth) => "Depth",
        Some(Phase::Creative) => "Creative",
        None => "Other",
    }
}

/// How many beside each other `count` cells stand, at most `across`, so that
/// the rows are even.
pub(crate) fn even(count: usize, across: usize) -> usize {
    if count <= across {
        count.max(1)
    } else {
        count.div_ceil(count.div_ceil(across))
    }
}

/// Cells under the name of their phase.
type Group = (Option<Phase>, Vec<Cell>);

/// The phases in rows, `across` cells wide: short ones share one.
pub(crate) fn bands(groups: impl IntoIterator<Item = Group>, across: usize) -> Vec<Vec<Group>> {
    let mut bands: Vec<Vec<Group>> = Vec::new();
    for group in groups {
        let taken = |band: &Vec<Group>| band.iter().map(|(_, cells)| cells.len()).sum::<usize>();
        match bands.last_mut().filter(|band| taken(band) + group.1.len() <= across) {
            Some(band) => band.push(group),
            None => bands.push(vec![group]),
        }
    }
    bands
}

/// All of `whose`'s macros, `width` logical px wide, filling the height there
/// is. A press on one, or on the picture over them, goes to it (`on_macro`).
#[component]
pub fn AllMacros(whose: Owner, width: f64, on_macro: EventHandler<String>) -> Element {
    let host = use_context::<Host>();
    let page = use_page(host, whose);
    let hand = use_hand(whose, page);
    // The one whose picture is shown: the last turned, else the first with
    // something to show.
    let mut last = use_signal(|| None::<String>);
    let mut follow = use_signal(|| None);
    let Some(shown) = page() else { return rsx! {} };
    let pictured = last().and_then(|name| shown.cell(&name).cloned());
    let pictured = pictured.or_else(|| shown.cells.iter().find(|cell| cell.shown.is_some()).cloned());
    let name = pictured.as_ref().map(|cell| cell.knob.name.clone()).unwrap_or_default();
    let of_picture = name.clone();
    rsx! {
        Ground { set: shown.set.clone(), width, follow,
            Slot { whose, cell: pictured, width, on_press: move |()| on_macro.call(of_picture.clone()) }
            MacroCells {
                class: "mp-all",
                scrolls: true,
                on_turn: move |(id, turn): (String, macro_cells::Turn)| {
                    let name = hand.name_of(&id);
                    if name.is_some() && *last.peek() != name {
                        last.set(name);
                    }
                    hand.turn(&id, turn);
                },
                on_tap: move |id: String| if let Some(name) = hand.name_of(&id) { on_macro.call(name) },
                on_type: host.on_type,
                on_follow: move |press| follow.set(Some(press)),
                Phases { whose, page: shown, pictured: name }
            }
        }
    }
}

#[component]
fn Phases(whose: Owner, page: Page, pictured: String) -> Element {
    let (across, size) = if page.cells.len() <= FEW {
        (2, Size::Wide)
    } else {
        (ACROSS, Size::Small)
    };
    let groups = page.groups().map(|(phase, cells)| (phase, cells.into_iter().cloned().collect()));
    rsx! {
        for band in bands(groups, across) {
            Band { key: "{band[0].0:?}", whose, band, across, size, pictured: pictured.clone() }
        }
    }
}

/// The phases of one row.
#[component]
fn Band(whose: Owner, band: Vec<Group>, across: usize, size: Size, pictured: String) -> Element {
    let gap = gap(size);
    let alone = band.len() == 1;
    let rows = band.iter().map(|(_, cells)| cells.len().div_ceil(across)).max().unwrap_or(1);
    let most = NAME + rows * (HIGH + gap) - gap;
    let phases = band.into_iter().map(|(phase, cells)| {
        // A wide column stays one, with nothing beside it.
        let beside = even(cells.len(), across);
        let columns = if alone && size == Size::Wide { across } else { beside };
        // As wide as its tiles are, whoever is beside it.
        let style = format!("flex: {beside} 1 {}px;", (beside - 1) * gap);
        (phase, cells, columns, style)
    });
    rsx! {
        div { class: "mp-band", style: "gap: {gap}px; max-height: {most}px;",
            for (phase, cells, columns, style) in phases {
                div { key: "{phase:?}", class: "mp-phase", "data-macro-phase": phase_name(phase), style,
                    span { class: "mp-name", {phase_name(phase)} }
                    Rows { whose, cells, pictured: pictured.clone(), size, columns }
                }
            }
        }
    }
}

/// Between two tiles, px.
fn gap(size: Size) -> usize {
    match size {
        Size::Row => 1,
        Size::Wide => 8,
        Size::Small => 6,
    }
}

/// Cells in rows of `columns`, `pictured` marked. Wide ones that don't fill
/// the last leave its rest empty.
#[component]
pub(crate) fn Rows(whose: Owner, cells: Vec<Cell>, pictured: String, size: Size, columns: usize) -> Element {
    let host = use_context::<Host>();
    let works = |cell: &Cell| host.works.zip(cell.shown).map_or(0.0, |(works, shown)| works.call(shown.block));
    let gap = gap(size);
    rsx! {
        div { class: "mp-rows", style: "gap: {gap}px;",
            for (n, row) in cells.chunks(columns.max(1)).enumerate() {
                div { key: "{n}", class: "mp-row", style: "gap: {gap}px;",
                    for cell in row {
                        MacroCell { key: "{cell.knob.name}", knob: drawn(whose, cell, cell.knob.name == pictured, works(cell)), size }
                    }
                    if size == Size::Wide {
                        for n in row.len()..columns {
                            span { key: "empty {n}" }
                        }
                    }
                }
            }
        }
    }
}

/// Keep each control wide enough to turn in a two-channel inspector.
#[must_use]
pub fn tile_columns(width: f64) -> usize {
    if width < 220. { 2 } else { ACROSS }
}

/// Filled tiles for an enclosing rack. Its scroll owns both the tiles and effects.
#[component]
pub fn MacroTiles(whose: Owner, width: f64, on_macro: EventHandler<String>) -> Element {
    let host = use_context::<Host>();
    let page = use_page(host, whose);
    let hand = use_hand(whose, page);
    let mut follow = use_signal(|| None);
    let Some(shown) = page() else { return rsx! {} };
    rsx! {
        Ground { set: shown.set, width, follow,
            MacroCells {
                class: "mp-tiles", scrolls: true,
                on_turn: move |(id, turn): (String, macro_cells::Turn)| hand.turn(&id, turn),
                on_tap: move |id: String| if let Some(name) = hand.name_of(&id) { on_macro.call(name) },
                on_type: host.on_type,
                on_follow: move |press| follow.set(Some(press)),
                Rows { whose, cells: shown.cells, pictured: String::new(), size: Size::Small, columns: tile_columns(width) }
            }
        }
    }
}
