//! Ignition's tabs on the web: the Lights page (launcher-view's
//! `LightsView`) with the stage as its feed. The stage is its own wasm
//! (`apps/stage-web`, Bevy on WebGPU), loaded only when an Ignition tab
//! opens, in a frame of the page's origin; told where the set is as it
//! changes (a `ShowPosition` posted to it), it plays the song's show.

use dioxus::prelude::*;
use launcher_model::navigation::Tab;

/// Where the stage's bundle is served, beside the page's.
pub const STAGE: &str = "stage/index.html";

#[component]
pub fn LightsTab(tab: Tab, realtime: bool, width: f64, #[props(default)] song: Option<String>, #[props(default)] position: Option<String>) -> Element {
    let src = match &song {
        Some(song) => format!("{STAGE}?song={}", song.replace(' ', "%20")),
        None => STAGE.to_owned(),
    };
    let status = match (realtime, &song) {
        (true, _) => "Realtime · the stage".to_owned(),
        (false, Some(song)) => format!("{song} · its show"),
        (false, None) => "The stage".to_owned(),
    };
    let _ = width;
    rsx! {
        launcher_view::LightsView {
            tab,
            status,
            feed: rsx! {
                iframe {
                    "data-stage": "",
                    "data-position": position.unwrap_or_default(),
                    src,
                    title: "The stage",
                    style: "position:absolute; inset:0; width:100%; height:100%; border:0; background:#000;",
                }
            },
        }
    }
}
