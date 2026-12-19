//! The title bar's empty parts move the window, as a Mac's do.

use dioxus::prelude::*;

/// A row of the title bar whose every empty part moves the window (a
/// double press zooms it): what's in it that takes a press stops it
/// (`stop_propagation` on `onpointerdown`). Headless, only the row.
#[component]
pub fn TitleDrag(style: &'static str, #[props(default)] children: Element) -> Element {
    #[cfg(feature = "window")]
    return rsx! { app_shell::ui::DragArea { style: style.to_owned(), {children} } };
    #[cfg(not(feature = "window"))]
    rsx! {
        div { style, {children} }
    }
}

/// The title bar's free middle: a press moves the window, a double press
/// zooms it. Headless, only the room.
#[component]
pub fn TitleSpace(#[props(default)] children: Element) -> Element {
    rsx! { TitleDrag { style: "flex:1 1 0; min-width:0; height:100%; position:relative;", {children} } }
}
