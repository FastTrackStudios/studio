//! A tab of the title strip, as Logic's: a document's glyph in its colour
//! and its title, lit when open. Session's are the set's songs, Keyflow's
//! its spaces.

use dioxus::prelude::*;

use crate::look::{DIM, TAB_H, TAB_OPEN};

/// One tab; a press on it calls `onpress` unless it's open. With `onclose`,
/// a ✕ at its end closes it, and so does a middle click anywhere on it.
/// `unsaved`: a dot says it has changes; `mark` in place of the glyph.
#[component]
pub fn TabFace(
    title: String,
    colour: Option<u32>,
    open: bool,
    onpress: EventHandler<()>,
    #[props(default)] onclose: Option<EventHandler<()>>,
    #[props(default)] unsaved: bool,
    #[props(default)] mark: Option<Element>,
) -> Element {
    let pad = if onclose.is_some() { "0 5px 0 10px" } else { "0 10px" };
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
            "data-tab-unsaved": "{unsaved}",
            title: "{title}",
            style: "flex:0 1 auto; min-width:60px; max-width:220px; height:{TAB_H}px; box-sizing:border-box; display:flex; align-items:center; gap:6px; padding:{pad}; \
                    border-radius:6px; background:{bg}; color:{ink}; font-size:13px; line-height:16px; font-weight:{weight}; cursor:default; overflow:hidden;",
            onpointerdown: move |event| event.stop_propagation(),
            onclick: move |_| {
                if !open {
                    onpress.call(());
                }
            },
            onauxclick: move |event| {
                if event.trigger_button() == Some(dioxus::html::input_data::MouseButton::Auxiliary)
                    && let Some(onclose) = onclose
                {
                    onclose.call(());
                }
            },
            if let Some(mark) = mark {
                {mark}
            } else {
                svg { width: "10", height: "12", view_box: "0 0 10 12", style: "flex:none; width:10px; height:12px;",
                    path { d: "M1 1h5l3 3v7H1z", fill: "{glyph}", fill_opacity: "0.85" }
                }
            }
            span { style: "flex:1 1 auto; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{title}" }
            if unsaved {
                div { title: "Not saved", style: "flex:none; width:6px; height:6px; border-radius:3px; background:{ink};" }
            }
            if let Some(onclose) = onclose {
                div {
                    "data-tab-close": "{title}",
                    title: "Close {title}",
                    style: "flex:none; width:16px; height:16px; display:flex; align-items:center; justify-content:center; border-radius:4px; cursor:pointer;",
                    // The tab's own press isn't meant.
                    onclick: move |event| {
                        event.stop_propagation();
                        onclose.call(());
                    },
                    svg { width: "8", height: "8", view_box: "0 0 8 8", style: "width:8px; height:8px;",
                        path { d: "M1 1l6 6M7 1l-6 6", fill: "none", stroke: "{ink}", stroke_width: "1.3", stroke_linecap: "round" }
                    }
                }
            }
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
