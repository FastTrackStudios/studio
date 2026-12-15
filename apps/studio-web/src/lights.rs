//! Ignition's tabs on the web: the Lights page (launcher-view's
//! `LightsView`) with the 3D stage as its feed.
//!
//! The stage is a page of its own (`apps/studio-web/stage-page`, served at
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
pub fn LightsTab(
    tab: Tab,
    realtime: bool,
    width: f64,
    library: Library,
    #[props(default)] seconds: Option<f64>,
    #[props(default)] folder: Option<String>,
    /// A laptop's arrangement, the transport and the song's progress (none:
    /// a phone's page).
    #[props(default)]
    arrangement: Option<Element>,
    /// A page of Ignition's opened (the Console's look and colour chips).
    #[props(default)]
    on_open: Option<EventHandler<Tab>>,
) -> Element {
    let _ = width;
    // The Console's asks: what its busk (the page's, shared) asks of the
    // desk goes to the stage page's engine; a page asked for opens.
    let on_light = EventHandler::new(move |ask: launcher_model::live_fx::LightAsk| match ask {
        launcher_model::live_fx::LightAsk::Drives(drives) => post_drives(&drives),
        launcher_model::live_fx::LightAsk::Open(tab) => {
            if let Some(open) = on_open {
                open.call(tab);
            }
        }
        // Not wired on the web yet: the desk's looks, effects, tags and
        // presets, and AUTO's planner, which read the desk the page hasn't.
        _ => {}
    });
    let status = match (realtime, seconds) {
        (true, _) => "Realtime · the stage".to_owned(),
        (false, Some(_)) => "The song's show".to_owned(),
        (false, None) => "The stage".to_owned(),
    };
    let org = matches!(library.drive, studio_web_assembly::AnyDrive::Web(_)).then(|| library.org.0.clone());
    // The show the song names, when its file is in the library: played on the stage at the song's seconds.
    let show = folder.as_deref().and_then(|folder| crate::library::song_show(&library, std::path::Path::new(folder)));
    let shows = show.as_ref().map_or_else(Default::default, |show| launcher_model::ignition::Shows { names: vec![show.name.clone()], loaded: Some(show.name.clone()), ..Default::default() });
    rsx! {
        launcher_view::LightsView {
            tab,
            status,
            shows,
            at: seconds.unwrap_or(0.0),
            feed: rsx! { IgnitionStage { org, seconds, show, library: library.clone() } },
            on_light,
            arrangement,
        }
    }
}

/// The stage's frame: the page's one way into Ignition's code (see the
/// module's note on the split).
#[component(lazy)]
pub fn IgnitionStage(org: Option<String>, seconds: Option<f64>, show: Option<crate::library::SongShow>, library: Library) -> Element {
    let src = match &org {
        Some(org) => format!("{}?org={org}{}", stage(), lights_query()),
        None => format!("{}?fixture{}", stage(), lights_query()),
    };
    // Where the song is, told to the stage as it moves.
    use_effect(use_reactive!(|(seconds,)| post_song(seconds)));
    // The song's show, read from Drive, and posted to the stage once it listens (it says so).
    let texts = use_resource(use_reactive!(|(show, library)| async move {
        use drive_access::DriveAccess as _;
        let show = show?;
        let read = |doc: drive_access::DocPath| {
            let library = library.clone();
            async move { library.drive.read(&library.org, &doc).await.ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned()) }
        };
        Some((read(show.session).await?, read(show.file).await?))
    }));
    let ready = use_signal(|| 0_u32);
    use_hook(|| {
        listen_for_stage(move || {
            let mut ready = ready;
            ready += 1;
        })
    });
    use_effect(move || {
        let _ = ready();
        if let Some(texts) = texts.read().as_ref() {
            post_show(texts.as_ref());
        }
    });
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

/// `then` called each time the stage's page says it listens (`{stage: "ready"}`).
fn listen_for_stage(then: impl Fn() + 'static) {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast as _;
        let heard = wasm_bindgen::closure::Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            let said = js_sys::Reflect::get(&event.data(), &"stage".into()).ok().and_then(|word| word.as_string());
            if said.as_deref() == Some("ready") {
                then();
            }
        });
        if let Some(window) = web_sys::window() {
            let _ = window.add_event_listener_with_callback("message", heard.as_ref().unchecked_ref());
        }
        // Listened to for the page's life.
        heard.forget();
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = then;
}

/// `{"show": {song, show}}` (the song's session text and its show file's) posted to
/// the stage's frame, or `{"show": null}` when the song has none.
fn post_show(texts: Option<&(String, String)>) {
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
        let show = match texts {
            Some((song, file)) => {
                let both = js_sys::Object::new();
                let _ = js_sys::Reflect::set(&both, &"song".into(), &song.as_str().into());
                let _ = js_sys::Reflect::set(&both, &"show".into(), &file.as_str().into());
                both.into()
            }
            None => wasm_bindgen::JsValue::NULL,
        };
        let message = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&message, &"show".into(), &show);
        let _ = frame.post_message(&message, "*");
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = texts;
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

/// `{"drives": [...]}` posted to the stage's frame: what the page's busk
/// asked of the desk, done by Ignition's engine there.
fn post_drives(drives: &[launcher_model::busk::Drive]) {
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
        let Ok(text) = serde_json::to_string(drives) else { return };
        let Ok(value) = js_sys::JSON::parse(&text) else { return };
        let message = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&message, &"drives".into(), &value);
        let _ = frame.post_message(&message, "*");
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = drives;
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
