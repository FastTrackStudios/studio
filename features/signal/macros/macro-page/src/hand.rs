//! What a finger on a cell writes.

use dioxus::prelude::*;
use effect_chains::{EffectsAction, Owner};
use macro_cells::{Follow, Knob, Reads, Turn};
use macro_sets::{Cell, Page};
use parameters::Normalized;
use signal::ChainAction;

use crate::{BESIDE, Host, STYLE};

/// It takes away what nobody hears: no colour of its own.
const LOW_CUT_COLOUR: &str = "#94a3b8";

/// What a drag on `name` of `owner` is told by: it is that macro's alone, and
/// never the same name's on another track that comes under the finger.
fn id_of(owner: Owner, name: &str) -> String {
    format!("{owner:?}/{name}")
}

/// The colour of `cell`: of the place in the sound it is about, else of what
/// it does.
pub(crate) fn colour(cell: &Cell) -> &'static str {
    if cell.knob.origin == macro_sets::LOW_CUT {
        return LOW_CUT_COLOUR;
    }
    cell.hz
        .map_or_else(|| macro_cells::colour(&cell.knob.family), macro_cells::colour_at)
}

/// `cell` of `owner` as it is drawn. `glow`: how hard its effect works.
pub(crate) fn drawn(owner: Owner, cell: &Cell, is_open: bool, glow: f64) -> Knob {
    let knob = &cell.knob;
    let reads = Reads::of(&knob.reads);
    // An EQ's region is flat in the middle, wherever it stands now.
    let from = (reads == Reads::Value).then(|| if knob.origin.starts_with(macro_sets::REGION) { 0.5 } else { 0.0 });
    Knob {
        id: id_of(owner, &knob.name),
        name: knob.name.clone(),
        label: knob.name.clone(),
        colour: colour(cell).to_owned(),
        value: knob.value.get(),
        rest: knob.rest().get(),
        reads,
        from,
        says: cell.says.clone(),
        off: cell.is_off,
        glow,
        open: is_open,
        ..Knob::default()
    }
}

/// The hand on a page's cells.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Hand {
    host: Host,
    owner: Owner,
    page: Memo<Option<Page>>,
    /// The macro this drag put on the track, if it did.
    made: Signal<Option<Made>>,
}

/// A macro a drag wrote with its first move.
#[derive(Debug, Clone, PartialEq)]
struct Made {
    name: String,
    /// The song has had it since. It shows it a moment later where it plays on
    /// another computer, and isn't written twice till then; gone after that,
    /// someone took it away under the finger.
    is_seen: bool,
}

pub(crate) fn use_hand(owner: Owner, page: Memo<Option<Page>>) -> Hand {
    let host = use_context::<Host>();
    let mut made = use_signal(|| None::<Made>);
    use_effect(move || {
        let page = page.read();
        let is_here = |name: &str| page.as_ref().and_then(|page| page.cell(name)).is_some_and(|cell| cell.is_stored);
        let is_new = made.peek().as_ref().is_some_and(|made| !made.is_seen && is_here(&made.name));
        if is_new && let Some(made) = made.write().as_mut() {
            made.is_seen = true;
        }
    });
    Hand { host, owner, page, made }
}

impl Hand {
    /// The macro `id` is, if it is still here.
    pub fn name_of(self, id: &str) -> Option<String> {
        let name = id.strip_prefix(&id_of(self.owner, ""))?;
        self.page.peek().as_ref()?.cell(name).map(|cell| cell.knob.name.clone())
    }

    pub fn turn(mut self, id: &str, turn: Turn) {
        // Let go of in any case: the drag is over.
        if turn == Turn::Let {
            self.host.held.call(false);
            return;
        }
        let Some(name) = self.name_of(id) else { return };
        let name = name.as_str();
        match turn {
            Turn::Took => {
                self.made.set(None);
                self.host.held.call(true);
            }
            Turn::To(to) => self.write(name, to),
            Turn::Rest => {
                // One that is only offered is at rest.
                let rest = {
                    let page = self.page.peek();
                    let cell = page.as_ref().and_then(|page| page.cell(name)).filter(|cell| cell.is_stored);
                    cell.map(|cell| cell.knob.rest().get())
                };
                let Some(rest) = rest else { return };
                self.made.set(None);
                self.host.held.call(true);
                self.write(name, rest);
                self.host.held.call(false);
            }
            Turn::Let => {}
        }
    }

    fn write(mut self, name: &str, to: f64) {
        let to = Normalized::new(to);
        let was_made = self.made.peek().as_ref().filter(|made| made.name == name).map(|made| made.is_seen);
        let (actions, is_seen) = {
            let page = self.page.peek();
            let Some(cell) = page.as_ref().and_then(|page| page.cell(name)) else {
                return;
            };
            let actions = match was_made {
                Some(true) if !cell.is_stored => return,
                Some(false) if !cell.is_stored => {
                    let action = ChainAction::SetMacro {
                        name: name.to_owned(),
                        value: to,
                    };
                    vec![EffectsAction { owner: self.owner, action }.into()]
                }
                _ => cell.turned(&self.host.project.peek(), self.owner, to),
            };
            (actions, cell.is_stored)
        };
        self.made.set(Some(Made {
            name: name.to_owned(),
            is_seen,
        }));
        for action in actions {
            self.host.run.call(action);
        }
    }
}

/// The page round the cells, of `set`, `close` to one of its macros or not: a
/// finger that turns one goes on wherever it is on it, over the picture too.
/// `follow` is the press the cells gave it. Where there is room beside the
/// picture the cells are there.
#[component]
pub(crate) fn Ground(
    set: String,
    width: f64,
    #[props(default)] close: Option<String>,
    follow: Signal<Option<Follow>>,
    /// Those of other cells on it, that another finger may be on.
    #[props(default)]
    also: Option<Signal<Option<Follow>>>,
    children: Element,
) -> Element {
    // Whose press it is, and where that is kept.
    let followed = move |event: &PointerEvent| {
        let pointer = event.pointer_id();
        [Some(follow), also].into_iter().flatten().find_map(|kept| {
            let held = (*kept.peek()).filter(|held| held.is_of(pointer))?;
            Some((kept, held))
        })
    };
    rsx! {
        style { {STYLE} }
        div { class: "mp", class: if width >= BESIDE { "mp-wide" }, "data-macro-page": "{set}", "data-macro-close": close,
            onpointermove: move |event: PointerEvent| {
                let Some((mut kept, held)) = followed(&event) else { return };
                let at = event.client_coordinates();
                if held.to(at.x, at.y) {
                    event.prevent_default();
                } else {
                    kept.set(None);
                }
            },
            onpointerup: move |event: PointerEvent| {
                if let Some((mut kept, held)) = followed(&event) {
                    kept.set(None);
                    held.up();
                }
            },
            onpointerleave: move |event: PointerEvent| {
                if let Some((mut kept, held)) = followed(&event) {
                    kept.set(None);
                    held.up();
                }
            },
            {children}
        }
    }
}
