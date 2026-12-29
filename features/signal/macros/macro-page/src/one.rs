//! One macro, close up: its picture, the macros of its phase beside it, and
//! every control it moves.

use dioxus::prelude::*;
use effect_chains::{BlockId, Owner};
use macro_cells::{Follow, Knob, MacroCell, MacroCells, Reads, Size, Turn};
use macro_sets::{Cell, Detail, LOW_CUT, Page, REGION};

use crate::all::{ACROSS, Rows, even};
use crate::hand::{Ground, colour, use_hand};
use crate::{Caption, Host, Slot, use_page, use_sets};

/// The macros shown beside `cell`: of an EQ its regions, else its phase's.
pub(crate) fn beside(page: &Page, cell: &Cell) -> Vec<Cell> {
    let is_region = |cell: &Cell| cell.knob.origin.starts_with(REGION) || cell.knob.origin == LOW_CUT;
    let of = is_region(cell);
    let all = page.cells.iter().filter(|other| {
        if of {
            is_region(other)
        } else {
            other.phase == cell.phase && !is_region(other)
        }
    });
    all.cloned().collect()
}

/// A control behind a macro, as a cell.
fn drawn(detail: &Detail, colour: &str) -> Knob {
    let at = detail.at();
    Knob {
        id: key(detail),
        name: detail.id().to_owned(),
        label: detail.parameter.name.clone(),
        colour: colour.to_owned(),
        value: at,
        rest: detail.parameter.normalize(detail.parameter.default).get(),
        reads: Reads::Value,
        // Up from the left, but what goes both ways from its middle.
        from: Some(if detail.parameter.min < 0.0 && detail.parameter.max > 0.0 {
            detail.parameter.normalize(0.0).get()
        } else {
            0.0
        }),
        says: Some(detail.text()),
        sweep: detail.swept_at().map(|[from, to]| (from, to)),
        quiet: true,
        ..Knob::default()
    }
}

fn key(detail: &Detail) -> String {
    format!("{:?}/{}/{}", detail.owner, detail.block, detail.id())
}

/// Macro `name` of `whose`, `width` logical px wide, filling the height there
/// is. Another beside it is pressed: `on_macro`. The whole effect behind it:
/// `on_effect`.
#[component]
pub fn OneMacro(whose: Owner, name: String, width: f64, on_macro: EventHandler<String>, on_effect: EventHandler<BlockId>) -> Element {
    let host = use_context::<Host>();
    let page = use_page(host, whose);
    let hand = use_hand(whose, page);
    let mut follow = use_signal(|| None);
    let behind = use_signal(|| None);
    let Some(shown) = page() else { return rsx! {} };
    let Some(cell) = shown.cell(&name).cloned() else {
        return rsx! {
            Ground { set: shown.set.clone(), width, follow, p { class: "mp-none", "{name} isn't there any more." } }
        };
    };
    let sisters = beside(&shown, &cell);
    let effect = cell.shown.map(|shown| shown.block).zip(host.effect_of(&cell));
    rsx! {
        Ground { set: shown.set.clone(), width, close: name.clone(), follow, also: behind,
            Slot { whose, cell: cell.clone(), width, is_large: true }
            div { class: "mp-all",
                MacroCells {
                    class: "mp-beside",
                    scrolls: true,
                    on_turn: move |(id, turn): (String, Turn)| hand.turn(&id, turn),
                    on_tap: move |id: String| if let Some(name) = hand.name_of(&id) { on_macro.call(name) },
                    on_type: host.on_type,
                    on_follow: move |press| follow.set(Some(press)),
                    Rows { whose, columns: even(sisters.len(), ACROSS), cells: sisters, pictured: name.clone(), size: Size::Small }
                }
                Caption { cell: cell.clone() }
                if cell.is_waiting() {
                    p { class: "mp-none", "Turn it: it comes in with the first turn." }
                } else {
                    Details { whose, cell: cell.clone(), follow: behind }
                }
                if let Some((effect, title)) = effect {
                    button { class: "mp-open", "data-macro-effect": "{effect.0}", onclick: move |_| on_effect.call(effect), "Open {title}" }
                }
            }
        }
    }
}

/// What a macro moves, two beside each other.
#[component]
fn Details(whose: Owner, cell: Cell, follow: Signal<Option<Follow>>) -> Element {
    let mut follow = follow;
    let host = use_context::<Host>();
    let sets = use_sets();
    let ink = colour(&cell);
    let details = sets.details(&host.project.read(), whose, &cell);
    let shown: Vec<Knob> = details.iter().map(|detail| drawn(detail, ink)).collect();
    let set = move |id: String, turn: Turn| {
        // Let go of in any case: a control may have gone under the finger.
        if turn == Turn::Let {
            host.held.call(false);
            return;
        }
        let found = details.iter().find(|detail| key(detail) == id);
        let Some(detail) = found else { return };
        match turn {
            Turn::Took => host.held.call(true),
            Turn::To(to) => {
                if let Some(action) = detail.set(to) {
                    host.run.call(action);
                }
            }
            Turn::Rest => {
                if let Some(action) = detail.set_to(detail.parameter.default) {
                    host.run.call(action);
                }
            }
            Turn::Let => {}
        }
    };
    rsx! {
        MacroCells {
            class: "mp-details",
            scrolls: true,
            on_turn: move |(id, turn): (String, Turn)| set(id, turn),
            on_follow: move |press| follow.set(Some(press)),
            for knob in shown {
                MacroCell { key: "{knob.id}", knob, size: Size::Wide }
            }
        }
    }
}
