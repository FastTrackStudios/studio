//! The toolbar's buttons.

use dioxus::prelude::*;
use theme::Look;

/// A button of the toolbar: an icon's path, or a word.
#[component]
pub fn Press(
    name: String,
    #[props(default)] icon: Option<&'static str>,
    #[props(default)] word: Option<String>,
    #[props(default)] on: bool,
    #[props(default)] off: bool,
    onpress: EventHandler<()>,
) -> Element {
    let look: std::sync::Arc<Look> = theme::current::use_look();
    let chrome = &look.chrome;
    let (ground, ink) = if on {
        (chrome.accent.css(), chrome.text_bright.css())
    } else {
        ("transparent".to_owned(), chrome.text.css())
    };
    let faded = if off { "0.35" } else { "1" };
    let wide = if word.is_some() { "0 10px" } else { "0 7px" };
    rsx! {
        div {
            "data-press": "{name}",
            "data-on": "{on}",
            role: "button",
            "aria-label": "{name}",
            title: "{name}",
            style: "flex:none; height:28px; min-width:28px; padding:{wide}; display:flex; align-items:center; justify-content:center; border-radius:6px; \
                    background:{ground}; color:{ink}; opacity:{faded}; font-size:12px; white-space:nowrap; cursor:pointer;",
            onclick: move |event: MouseEvent| {
                event.stop_propagation();
                if !off {
                    onpress.call(());
                }
            },
            if let Some(path) = icon {
                svg { width: "16", height: "16", view_box: "0 0 16 16", style: "width:16px; height:16px;",
                    path { d: path, fill: "none", stroke: "{ink}", stroke_width: "1.5", stroke_linecap: "round", stroke_linejoin: "round" }
                }
            }
            if let Some(word) = word { "{word}" }
        }
    }
}

/// A line between two runs of buttons.
#[component]
pub fn Gap() -> Element {
    let look = theme::current::use_look();
    rsx! {
        div { style: "flex:none; width:1px; height:18px; margin:0 5px; background:{look.chrome.border.css()};" }
    }
}

/// The icons, 16 by 16.
pub mod icon {
    pub const LESS_TIME: &str = "M2 8h4M4.5 5.5 7 8l-2.5 2.5M14 8h-4M11.5 5.5 9 8l2.5 2.5";
    pub const MORE_TIME: &str = "M7 8H2M4.5 5.5 2 8l2.5 2.5M9 8h5M11.5 5.5 14 8l-2.5 2.5";
    pub const SHORTER: &str = "M8 2v4M5.5 3.5 8 6l2.5-2.5M8 14v-4M5.5 12.5 8 10l2.5 2.5";
    pub const TALLER: &str = "M8 7V2M5.5 4.5 8 2l2.5 2.5M8 9v5M5.5 11.5 8 14l2.5-2.5";
    pub const QUIET: &str = "M2 8h2l1.5-2 2 4 2-4L11 8h3";
    pub const LOUD: &str = "M2 8h1.5L5.5 2.5l3 11 2.5-8L12.5 8H14";
    pub const SELECTION: &str = "M2 5V2h3M11 2h3v3M14 11v3h-3M5 14H2v-3M5 8h6";
    pub const ALL: &str = "M2 5V2h3M11 2h3v3M14 11v3h-3M5 14H2v-3";
    pub const FOLLOW: &str = "M4 2v12M7 5l4 3-4 3M13 2v12";
}
