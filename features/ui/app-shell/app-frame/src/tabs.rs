//! A tab of the title strip, as Logic's: a document's glyph in its colour
//! and its title, lit when open. Session's are the set's songs, Keyflow's
//! its spaces.

use dioxus::prelude::*;

use crate::look::{DIM, TAB_H, TAB_OPEN};

/// One tab; a press on it calls `onpress` unless it's open.
#[component]
pub fn TabFace(title: String, colour: Option<u32>, open: bool, onpress: EventHandler<()>) -> Element {
    let (bg, ink, weight) = if open {
        (TAB_OPEN, "#e8e9ec", 600)
    } else {
        ("transparent", DIM, 500)
    };
    let glyph = colour.map_or_else(|| DIM.to_owned(), |c| format!("#{c:06x}"));
    rsx! {
        div {
            "data-tab": "{title}",
            "data-tab-open": "{open}",
            title: "{title}",
            style: "flex:0 1 auto; min-width:60px; max-width:220px; height:{TAB_H}px; box-sizing:border-box; display:flex; align-items:center; gap:6px; padding:0 10px; \
                    border-radius:6px; background:{bg}; color:{ink}; font-size:13px; line-height:16px; font-weight:{weight}; cursor:default; overflow:hidden;",
            onpointerdown: move |event| event.stop_propagation(),
            onclick: move |_| {
                if !open {
                    onpress.call(());
                }
            },
            svg { width: "10", height: "12", view_box: "0 0 10 12", style: "flex:none; width:10px; height:12px;",
                path { d: "M1 1h5l3 3v7H1z", fill: "{glyph}", fill_opacity: "0.85" }
            }
            span { style: "flex:1 1 auto; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{title}" }
        }
    }
}

/// The strip's +, after the tabs: `onpress` with the press's x (where its
/// menu drops).
#[component]
pub fn NewTab(title: &'static str, onpress: EventHandler<f64>) -> Element {
    rsx! {
        div {
            "data-tab-new": "",
            title: "{title}",
            style: "flex:none; width:22px; height:16px; display:flex; align-items:center; justify-content:center; border-radius:4px; color:#8b9099; cursor:pointer;",
            onpointerdown: move |event| event.stop_propagation(),
            onclick: move |event| onpress.call(event.client_coordinates().x),
            svg { width: "12", height: "12", view_box: "0 0 16 16", style: "width:12px; height:12px;",
                path { d: "M8 3v10M3 8h10", fill: "none", stroke: "#8b9099", stroke_width: "1.8", stroke_linecap: "round" }
            }
        }
    }
}
