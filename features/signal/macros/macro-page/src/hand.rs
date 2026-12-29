//! What a finger on a cell writes.

use dioxus::prelude::*;
use effect_chains::{EffectsAction, Owner};
use macro_cells::{Follow, Knob, Reads, Turn, colour};
use macro_sets::{Cell, Page};
use parameters::Normalized;
use signal::ChainAction;

use crate::{BESIDE, Host, STYLE};

/// What a drag on `name` of `owner` is told by: it is that macro's alone, and
/// never the same name's on another track that comes under the finger.
fn id_of(owner: Owner, name: &str) -> String {
    format!("{owner:?}/{name}")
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
        colour: colour(&knob.family).to_owned(),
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
    /// The macro this drag wrote first, by name. The song may show it a
    /// moment later (it plays on another computer): it isn't written twice.
    written: Signal<Option<String>>,
}

pub(crate) fn use_hand(owner: Owner, page: Memo<Option<Page>>) -> Hand {
    let host = use_context::<Host>();
    let written = use_signal(|| None);
    Hand {
        host,
        owner,
        page,
        written,
    }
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
                self.written.set(None);
                self.host.held.call(true);
            }
            Turn::To(to) => self.write(name, to),
            Turn::Rest => {
                let rest = self.page.peek().as_ref().and_then(|page| Some(page.cell(name)?.knob.rest().get()));
                let Some(rest) = rest else { return };
                self.written.set(None);
                self.host.held.call(true);
                self.write(name, rest);
                self.host.held.call(false);
            }
            Turn::Let => {}
        }
    }

    fn write(mut self, name: &str, to: f64) {
        let to = Normalized::new(to);
        let is_written = self.written.peek().as_deref() == Some(name);
        let actions = {
            let page = self.page.peek();
            let Some(cell) = page.as_ref().and_then(|page| page.cell(name)) else {
                return;
            };
            if is_written && !cell.is_stored {
                let action = ChainAction::SetMacro {
                    name: name.to_owned(),
                    value: to,
                };
                vec![EffectsAction { owner: self.owner, action }.into()]
            } else {
                cell.turned(&self.host.project.peek(), self.owner, to)
            }
        };
        self.written.set(Some(name.to_owned()));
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
    children: Element,
) -> Element {
    let mut follow = follow;
    let is_followed = move |event: &PointerEvent| follow.peek().filter(|follow| follow.is_of(event.pointer_id()));
    rsx! {
        style { {STYLE} }
        div { class: "mp", class: if width >= BESIDE { "mp-wide" }, "data-macro-page": "{set}", "data-macro-close": close,
            onpointermove: move |event: PointerEvent| {
                let Some(held) = is_followed(&event) else { return };
                let at = event.client_coordinates();
                if held.to(at.x, at.y) {
                    event.prevent_default();
                } else {
                    follow.set(None);
                }
            },
            onpointerup: move |event: PointerEvent| {
                if let Some(held) = is_followed(&event) {
                    follow.set(None);
                    held.up();
                }
            },
            onpointerleave: move |event: PointerEvent| {
                if let Some(held) = is_followed(&event) {
                    follow.set(None);
                    held.up();
                }
            },
            {children}
        }
    }
}
