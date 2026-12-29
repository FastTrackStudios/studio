//! Every macro of a track, by phase.

use dioxus::prelude::*;
use effect_chains::Owner;
use macro_cells::{MacroCell, MacroCells};
use macro_sets::{Cell, Page};
use signal::Phase;

use crate::hand::{Ground, drawn, use_hand};
use crate::{Caption, Host, Slot, use_page};

/// The most cells beside each other.
const ACROSS: usize = 4;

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

/// How many beside each other `count` cells stand, so that the rows are even
/// and none has more than [`ACROSS`].
pub(crate) fn across(count: usize) -> usize {
    if count <= ACROSS {
        ACROSS
    } else {
        count.div_ceil(count.div_ceil(ACROSS))
    }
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
            Slot { whose, cell: pictured.clone(), width, on_press: move |()| on_macro.call(of_picture.clone()) }
            div { class: "mp-side",
                if let Some(cell) = pictured { Caption { cell } }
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
}

#[component]
fn Phases(whose: Owner, page: Page, pictured: String) -> Element {
    rsx! {
        for (phase, cells) in page.groups() {
            div { key: "{phase:?}", class: "mp-phase", "data-macro-phase": phase_name(phase),
                span { class: "mp-name", {phase_name(phase)} }
                Rows { whose, cells: cells.into_iter().cloned().collect::<Vec<Cell>>(), pictured: pictured.clone() }
            }
        }
    }
}

/// Cells in even rows, `pictured` marked.
#[component]
pub(crate) fn Rows(whose: Owner, cells: Vec<Cell>, pictured: String) -> Element {
    let host = use_context::<Host>();
    let works = |cell: &Cell| host.works.zip(cell.shown).map_or(0.0, |(works, shown)| works.call(shown.block));
    rsx! {
        div { class: "mp-rows",
            for (n, row) in cells.chunks(across(cells.len())).enumerate() {
                div { key: "{n}", class: "mp-row",
                    for cell in row {
                        MacroCell { key: "{cell.knob.name}", knob: drawn(whose, cell, cell.knob.name == pictured, works(cell)), tall: true }
                    }
                }
            }
        }
    }
}
