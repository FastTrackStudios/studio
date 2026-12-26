//! The line that says this song's edits aren't being written to disk (it's
//! full, or gone): lasting, as quitting then loses them. It goes by
//! itself once they're written. And the line for what happened to the song
//! by itself (a recording stopped, a folder of its own), until it's closed.

use dioxus::prelude::*;

use crate::screen::Screen;

/// What the line says.
#[must_use]
pub fn says(why: &str) -> String {
    format!("Edits aren't being written to disk ({why}). Don't quit: they're written as soon as they can be.")
}

const LINE: &str = "flex:0 0 auto; min-height:40px; display:flex; align-items:center; gap:10px; padding:4px 12px; font-size:13px; border-bottom:1px solid #2e2e33; background:#18181b;";

/// What happened by itself, under the bars until it's closed.
#[component]
pub fn ToldHere() -> Element {
    let home = try_use_context::<components::WindowKeys>();
    let screen: Screen = use_context();
    let mut told = screen.told;
    let Some(says) = told() else {
        return rsx! {};
    };
    rsx! {
        div {
            "data-testid": "told",
            style: LINE,
            div { style: "flex:0 0 auto; width:8px; height:8px; border-radius:4px; background:#f59e0b;" }
            div { style: "flex:1 1 0; min-width:0;", "{says}" }
            div {
                "data-testid": "told-close",
                title: "Close",
                style: "flex:0 0 auto; width:28px; height:28px; display:flex; align-items:center; justify-content:center; font-size:16px; color:#a1a1aa; cursor:pointer;",
                onclick: move |_| { told.set(None); if let Some(home) = home { home.0.call(()); } },
                "×"
            }
        }
    }
}

/// The line under the bars, for as long as it's so.
#[component]
pub fn UnwrittenHere() -> Element {
    let screen: Screen = use_context();
    let Some(why) = (screen.unwritten)() else {
        return rsx! {};
    };
    let says = says(&why);
    rsx! {
        div {
            "data-testid": "unwritten",
            style: LINE,
            div { style: "flex:0 0 auto; width:8px; height:8px; border-radius:4px; background:#ef4444;" }
            div { style: "flex:1 1 0; min-width:0;", "{says}" }
        }
    }
}
