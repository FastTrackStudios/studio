//! The way to a new track where tracks go: under the last one, in the
//! track panel (the arrangement's `below_tracks`).

use crate::prelude::*;

/// A dashed plus; `on_press` adds the track.
#[component]
pub fn NewTrackBelow(on_press: EventHandler<()>) -> Element {
    rsx! {
        document::Style { ".fts-new-track:hover {{ border-color: #6b7079; border-style: solid; background: #24262b; }}" }
        div {
            "data-toolbar-widget": "NewTrackBelow",
            title: "New track",
            class: "fts-new-track",
            style: "flex:none; width:26px; height:26px; display:flex; align-items:center; justify-content:center; border-radius:7px; \
                    border:1px dashed #3a3c42; background:transparent; cursor:pointer;",
            onclick: move |_| on_press.call(()),
            svg { width: "14", height: "14", view_box: "0 0 16 16", style: "width:14px; height:14px;",
                path { d: "M8 3v10M3 8h10", fill: "none", stroke: "#9ca0a8", stroke_width: "1.8", stroke_linecap: "round" }
            }
        }
    }
}
