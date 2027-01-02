//! What comes up from the foot over a page, the page still there behind it.

use dioxus::prelude::*;
use marker::MarkId;

use crate::bars::{LineBox, Menu};
use crate::frame::{Frame, Slots};
use crate::icon::{I, Icon};
use crate::mix::BusSheet;
use crate::places::MarkerSheet;
use crate::strips::StripSheet;

/// The sheet that's up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Showing {
    /// Under the mode button.
    Menu,
    More,
    /// Under the line's sign.
    Line,
    Marker(MarkId),
    /// What the mixer's levels go into.
    Buses,
    /// The strips the FX page can go to.
    Strips,
    Pin,
    /// The song's mastering section.
    Mastering,
}

/// The one that's up.
#[component]
pub(crate) fn Sheets(
    on_back: Callback<()>,
    options: crate::Options,
    slots: Slots,
    also: Vec<String>,
    on_also: Callback<usize>,
    extra: Option<Element>,
) -> Element {
    let shows = use_context::<Frame>().shows;
    match shows() {
        None => rsx! {},
        Some(Showing::More) => rsx! { crate::bars::More { options, on_back } },
        Some(Showing::Menu) => rsx! { Menu { slots, also, on_also } },
        Some(Showing::Line) => rsx! { LineBox { extra } },
        Some(Showing::Marker(id)) => rsx! { MarkerSheet { key: "{id.0}", id } },
        Some(Showing::Buses) => rsx! { BusSheet {} },
        Some(Showing::Strips) => rsx! { StripSheet {} },
        Some(Showing::Mastering) => rsx! { crate::mastering::MasteringSheet { mastering: options.mastering } },
        Some(Showing::Pin) => rsx! { StripSheet { pin:true } },
    }
}

/// A sheet, closed by its cross or by a press beside it (`on_close`, else
/// it only goes). One that `types` stands at the top: a phone's keyboard
/// comes up over the foot.
#[component]
pub(crate) fn Sheet(
    name: String,
    #[props(default)] types: bool,
    #[props(default)] on_close: Option<EventHandler<()>>,
    children: Element,
) -> Element {
    let mut shows = use_context::<Frame>().shows;
    let mut close = move || match on_close {
        Some(on_close) => on_close.call(()),
        None => shows.set(None),
    };
    rsx! {
        div { class: "st-scrim", "data-touch": "sheet-away", onclick: move |_| close() }
        div { class: "st-sheet", class: if types { "types" }, role: "dialog", aria_label: "{name}", "data-touch-sheet": "{name}",
            div { class: "st-sheet-head",
                span { "{name}" }
                button { "data-touch": "sheet-close", aria_label: "Close", onclick: move |_| close(), Icon { name: I::Close, size: 24 } }
            }
            div { class: "st-scroll", {children} }
        }
    }
}

/// A box down from the top's right, closed by a press beside it.
#[component]
pub(crate) fn Under(name: String, #[props(default)] wide: bool, children: Element) -> Element {
    let mut shows = use_context::<Frame>().shows;
    rsx! {
        div { class: "st-scrim", "data-touch": "sheet-away", onclick: move |_| shows.set(None) }
        div { class: if wide { "st-drop wide" } else { "st-drop" }, role: "dialog", aria_label: "{name}", "data-touch-sheet": "{name}", {children} }
    }
}
