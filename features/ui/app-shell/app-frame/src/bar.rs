//! What the bars are built of, as Logic's: round buttons in a pill, the
//! display's dark wells and the lines between their parts.

use dioxus::prelude::*;

use crate::look::{INK, LCD, PILL, RIM};

/// A button of a pill: its glyph (16 by 16), lit in `lit`'s colour.
pub fn pill_button(mark: &'static str, title: String, lit: Option<&'static str>, glyph: Element, onclick: EventHandler<()>) -> Element {
    pill_button_with(mark, title, lit, glyph, onclick, None)
}

/// [`pill_button`] with a menu on a right press (`menu`, at the press's x).
pub fn pill_button_with(
    mark: &'static str,
    title: String,
    lit: Option<&'static str>,
    glyph: Element,
    onclick: EventHandler<()>,
    menu: Option<EventHandler<f64>>,
) -> Element {
    let bg = lit.unwrap_or("transparent");
    rsx! {
        div {
            key: "{mark}",
            "data-title-button": "{mark}",
            "data-lit": lit.is_some(),
            title: "{title}",
            style: "flex:none; width:36px; height:26px; display:flex; align-items:center; justify-content:center; border-radius:999px; background:{bg}; cursor:pointer;",
            onpointerdown: move |event| event.stop_propagation(),
            ondoubleclick: move |event| event.stop_propagation(),
            // A right press opens its menu (a secondary press: Blitz may not
            // send `contextmenu`).
            onmousedown: move |event| {
                if event.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary)
                    && let Some(menu) = menu
                {
                    event.prevent_default();
                    event.stop_propagation();
                    menu.call(event.client_coordinates().x);
                }
            },
            onclick: move |event| {
                if event.trigger_button() != Some(dioxus::html::input_data::MouseButton::Secondary) {
                    onclick.call(());
                }
            },
            svg { width: "16", height: "16", view_box: "0 0 16 16", style: "width:16px; height:16px;", {glyph} }
        }
    }
}

/// A pill: its buttons as one unit.
#[component]
pub fn Pill(children: Element) -> Element {
    rsx! {
        div { style: "flex:none; display:flex; align-items:center; gap:2px; padding:3px; border-radius:999px; background:{PILL}; border:1px solid {RIM};",
            {children}
        }
    }
}

/// A group of the display: a dark well, its parts side by side.
/// `joined`: something sits against its left edge (the loop's half pill).
#[component]
pub fn Group(mark: &'static str, #[props(default)] joined: bool, children: Element) -> Element {
    let radius = if joined { "0 9px 9px 0" } else { "9px" };
    rsx! {
        div {
            "data-title-group": "{mark}",
            style: "flex:none; height:34px; box-sizing:border-box; display:flex; align-items:stretch; border-radius:{radius}; background:{LCD}; border:1px solid {RIM}; color:{INK}; overflow:hidden;",
            onpointerdown: move |event| event.stop_propagation(),
            ondoubleclick: move |event| event.stop_propagation(),
            {children}
        }
    }
}

/// The line between two parts of a group.
#[component]
pub fn Divider() -> Element {
    rsx! { div { style: "flex:none; width:1px; margin:7px 0; background:{RIM};" } }
}
