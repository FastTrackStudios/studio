//! The button of the audio tools' toolbars.

use dioxus::prelude::*;
use theme::Look;

/// How tall what a finger presses is.
pub const FINGER: f64 = 44.0;

/// A button of an editor's toolbar: an icon's path, or a word.
#[component]
pub fn Press(
    name: String,
    #[props(default)] icon: Option<&'static str>,
    #[props(default)] word: Option<String>,
    #[props(default)] on: bool,
    #[props(default)] off: bool,
    /// A finger's size.
    #[props(default)]
    tall: bool,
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
    // Its sides are padded: an icon's is as wide as it's tall.
    let (high, least) = if tall { (FINGER, FINGER - 14.0) } else { (28.0, 28.0) };
    rsx! {
        div {
            "data-press": "{name}",
            "data-on": "{on}",
            role: "button",
            "aria-label": "{name}",
            title: "{name}",
            style: "flex:none; height:{high}px; min-width:{least}px; padding:{wide}; display:flex; align-items:center; justify-content:center; border-radius:6px; \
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
