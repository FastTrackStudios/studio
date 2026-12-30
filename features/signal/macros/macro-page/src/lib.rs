//! A track's effects as macros. Zoomed out it is all of them, by the phase
//! of the mix they belong to ([`AllMacros`]); zoomed in it is one
//! ([`OneMacro`]): its picture, the macros beside it, and every control it
//! moves. Whole effects are the host's to show.
//!
//! What is offered comes from `macro-sets`, so it is never empty, and nothing
//! is written until something is turned. Over a [`Host`] in context, so a
//! phone and a window use the same pages.

mod all;
mod hand;
mod one;

use std::rc::Rc;

use dioxus::prelude::*;
use effect_chains::{BlockId, Owner};
use macro_sets::{Cell, Page, Place, Sets};
use project::{ProjectAction, ProjectState};
use signal::Block;

pub use self::all::{AllMacros, MacroTiles, phase_name, tile_columns};
use self::hand::drawn;
pub use self::one::OneMacro;

const STYLE: &str = include_str!("page.css");
/// A picture's height by its width: at most (16:9), and at least.
const TALL: [f64; 2] = [0.5625, 0.44];

/// The block, optional band, and action for a tap without a drag.
pub type PictureRequest = (BlockId, Option<u32>, Option<EventHandler<()>>);

/// What the pages need of whoever shows them.
#[derive(Clone, Copy, PartialEq)]
pub struct Host {
    pub project: ReadSignal<ProjectState>,
    pub run: Callback<ProjectAction>,
    /// A drag begins (true) or ends: what it writes is one step of undo.
    pub held: Callback<bool>,
    /// The live picture of an effect, to play with a finger (of an EQ: about
    /// this band, from 1). `None` where there are no pictures.
    pub picture: Option<Callback<PictureRequest, Option<Element>>>,
    /// What an effect is called.
    pub title: Callback<Block, String>,
    /// How hard an effect works now, 0 to 1. `None` where nobody can say.
    pub works: Option<Callback<BlockId, f64>>,
    /// To type a macro's value at a place: its name, and where.
    pub on_type: Option<EventHandler<(String, f64, f64)>>,
}

impl Host {
    /// What the effect is called whose picture `cell` has; before it is there
    /// too.
    fn effect_of(self, cell: &Cell) -> Option<String> {
        if let Some(added) = &cell.adds {
            return Some(self.title.call(added.block.clone()));
        }
        let project = self.project.read();
        let (_, _, block) = project.effects.block(cell.shown?.block.0)?;
        Some(self.title.call(block.clone()))
    }
}

/// The sets, read once for a window.
#[derive(Clone)]
struct Library(Rc<Sets>);

/// The sets this window has: the ones [`use_sets_provider`] gave, or the ones
/// that come with the app.
#[must_use]
pub fn use_sets() -> Rc<Sets> {
    use_hook(|| {
        let given = try_consume_context::<Library>();
        given
            .unwrap_or_else(|| dioxus::core::provide_root_context(Library(Rc::new(Sets::factory()))))
            .0
    })
}

/// For everything under here, `sets`: with a person's own among them.
pub fn use_sets_provider(sets: impl FnOnce() -> Sets) {
    use_context_provider(|| Library(Rc::new(sets())));
}

/// The macros of `whose`, again with each change of the song.
fn use_page(host: Host, whose: Owner) -> Memo<Option<Page>> {
    let sets = use_sets();
    use_memo(use_reactive!(|whose| {
        let project = host.project.read();
        Some(sets.page(&Place::of(&project, whose)?))
    }))
}

/// From this width on the cells are beside the picture: a phone on its side
/// has no room for them under it.
pub const BESIDE: f64 = 660.0;
/// A finger that went further than this didn't press, px.
const STILL: f64 = 8.0;

/// The picture's place, as wide as the page. It gives way to the macros as
/// far as it can; from there they scroll. An effect with no picture has the
/// macro's own name and value there, so that nothing under it moves.
#[component]
fn Slot(whose: Owner, cell: Option<Cell>, width: f64, #[props(default)] is_large: bool, on_press: Option<EventHandler<()>>) -> Element {
    let host = use_context::<Host>();
    let mut down = use_signal(|| None::<(f64, f64)>);
    let Some((show, cell)) = host.picture.zip(cell) else {
        return rsx! {};
    };
    let picture = cell.shown.and_then(|shown| {
        let band = shown.band.and_then(|band| u32::try_from(band + 1).ok());
        show.call((shown.block, band, on_press))
    });
    let [most, least] = TALL.map(|tall| (width * tall).round());
    let least = if is_large { most } else { least };
    let size = if width >= BESIDE {
        String::new()
    } else {
        format!("flex-basis:{most}px; min-height:{least}px;")
    };
    let name = &cell.knob.name;
    rsx! {
        div { class: "mp-slot", style: "{size}", "data-macro-picture": "{name}",
            onpointerdown: move |event| {
                let at = event.client_coordinates();
                down.set(Some((at.x, at.y)));
            },
            onclick: move |event| {
                let at = event.client_coordinates();
                let is_press = down.take().is_none_or(|(x, y)| (at.x - x).hypot(at.y - y) <= STILL);
                if let Some(press) = on_press.filter(|_| is_press) {
                    press.call(());
                }
            },
            match picture {
                Some(picture) => picture,
                None => {
                    let knob = drawn(whose, &cell, false, 0.0);
                    rsx! {
                        div { class: "mp-plain",
                            b { "{name}" }
                            span { {macro_cells::readout(&knob)} }
                        }
                    }
                }
            }
        }
    }
}

/// A macro's name, in its colour, and its effect's.
#[component]
fn Caption(cell: Cell) -> Element {
    let host = use_context::<Host>();
    let effect = host.effect_of(&cell);
    rsx! {
        div { class: "mp-title",
            b { style: "color: color-mix(in oklab, {hand::colour(&cell)} 78%, white);", "{cell.knob.name}" }
            if let Some(effect) = effect { span { "{effect}" } }
        }
    }
}

#[cfg(test)]
mod tests;
