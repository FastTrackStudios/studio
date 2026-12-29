//! What comes up from the foot over a page, the page still there behind it.

use dioxus::prelude::*;
use marker::MarkId;

use crate::icon::{I, Icon};
use crate::mix::BusSheet;
use crate::places::{MarkerSheet, PlacesSheet};

/// The sheet that's up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Showing {
    Places,
    Marker(MarkId),
    /// What the mixer's levels go into.
    Buses,
}

/// Which sheet is up, if any: every page's.
#[derive(Clone, Copy)]
pub(crate) struct Shows(pub Signal<Option<Showing>>);

/// The one that's up.
#[component]
pub(crate) fn Sheets() -> Element {
    let Shows(shows) = use_context();
    match shows() {
        None => rsx! {},
        Some(Showing::Places) => rsx! { PlacesSheet {} },
        Some(Showing::Marker(id)) => rsx! { MarkerSheet { key: "{id.0}", id } },
        Some(Showing::Buses) => rsx! { BusSheet {} },
    }
}

/// A sheet, closed by its cross or by a press beside it (`on_close`, else
/// it only goes).
#[component]
pub(crate) fn Sheet(name: String, #[props(default)] on_close: Option<EventHandler<()>>, children: Element) -> Element {
    let Shows(mut shows) = use_context();
    let mut close = move || match on_close {
        Some(on_close) => on_close.call(()),
        None => shows.set(None),
    };
    rsx! {
        div { class: "st-scrim", "data-touch": "sheet-away", onclick: move |_| close() }
        div { class: "st-sheet", role: "dialog", aria_label: "{name}", "data-touch-sheet": "{name}",
            div { class: "st-sheet-head",
                span { "{name}" }
                button { "data-touch": "sheet-close", aria_label: "Close", onclick: move |_| close(), Icon { name: I::Close, size: 24 } }
            }
            div { class: "st-scroll", {children} }
        }
    }
}
