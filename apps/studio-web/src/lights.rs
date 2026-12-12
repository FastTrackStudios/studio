//! Ignition's tabs on the web: the Lights page (launcher-view's
//! `LightsView`) with the 3D stage as its feed.
//!
//! The stage is a page of its own (`apps/stage-page`, served at
//! `stage/`), held in a frame and fetched only when an Ignition tab first
//! opens. It can't be a wasm-split chunk of this page: Bevy and Frame's
//! GPU renderer don't build into one binary (docs/web.md, "Ignition's
//! stage"). This page tells it where the song is and, once the browser
//! runs Ignition, posts its lighting engine's universes (an `ArrayBuffer`,
//! each universe as its number, u16 little endian, and 512 levels).
//!
//! **The split.** Ignition's code that lives in this page (the stage's
//! frame now; its desk, busk and effects as they come) is reached only
//! through [`IgnitionStage`], a lazy component: with dx's wasm-split a
//! chunk of its own, fetched when an Ignition tab first opens.

use dioxus::prelude::*;
use launcher_model::navigation::Tab;

use crate::library::Library;

/// Where the stage's page is served, beside this app's files (`<base>/stage/`):
/// an absolute path, because the page itself may be at `/setlists/<id>`.
pub fn stage() -> String {
    format!("{}/stage/index.html", crate::browser::app())
}

#[component]
pub fn LightsTab(tab: Tab, realtime: bool, width: f64, library: Library, #[props(default)] seconds: Option<f64>) -> Element {
    let _ = width;
    let status = match (realtime, seconds) {
        (true, _) => "Realtime · the stage".to_owned(),
        (false, Some(_)) => "The song's show".to_owned(),
        (false, None) => "The stage".to_owned(),
    };
    let org = matches!(library.drive, studio_web_assembly::AnyDrive::Web(_)).then(|| library.org.0.clone());
    rsx! {
        launcher_view::LightsView {
            tab,
            status,
            feed: rsx! { IgnitionStage { org, seconds } },
        }
    }
}

/// The stage's frame: the page's one way into Ignition's code (see the
/// module's note on the split).
#[component(lazy)]
pub fn IgnitionStage(org: Option<String>, seconds: Option<f64>) -> Element {
    let src = match &org {
        Some(org) => format!("{}?org={org}{}", stage(), lights_query()),
        None => format!("{}?fixture{}", stage(), lights_query()),
    };
    // Where the song is, told to the stage as it moves.
    use_effect(move || post_song(seconds));
    rsx! {
        iframe {
            id: "ignition-stage-frame",
            "data-stage-frame": "",
            src,
            title: "The stage",
            style: "position:absolute; inset:0; width:100%; height:100%; border:0; background:#000;",
        }
    }
}

/// `&lights=…` passed on, when this page was opened with one.
fn lights_query() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        let location = web_sys::window().map(|window| window.location());
        // The public demo takes no lights link from its address (no output, no other machine's lights).
        if location.as_ref().and_then(|location| location.pathname().ok()).is_some_and(|path| crate::opening::is_demo_path(&path)) {
            return String::new();
        }
        let search = location.and_then(|location| location.search().ok()).unwrap_or_default();
        search.trim_start_matches('?').split('&').find(|pair| pair.starts_with("lights=")).map(|pair| format!("&{pair}")).unwrap_or_default()
    }
    #[cfg(not(target_arch = "wasm32"))]
    String::new()
}

/// `{"song": seconds | null}` posted to the stage's frame.
fn post_song(seconds: Option<f64>) {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast as _;
        let Some(frame) = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.get_element_by_id("ignition-stage-frame"))
            .and_then(|element| element.dyn_into::<web_sys::HtmlIFrameElement>().ok())
            .and_then(|frame| frame.content_window())
        else {
            return;
        };
        let message = js_sys::Object::new();
        let song = seconds.map_or(wasm_bindgen::JsValue::NULL, wasm_bindgen::JsValue::from_f64);
        let _ = js_sys::Reflect::set(&message, &"song".into(), &song);
        let _ = frame.post_message(&message, "*");
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = seconds;
}
