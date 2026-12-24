//! The `Stage` component: the stage drawn in a canvas of the page's.
//!
//! Bevy's web loop is made once a page, so the stage is started once and
//! its canvas kept; each `Stage` moves the canvas into its own element.
//! Every animation frame the feed writes the stage's universes (the
//! renderer reads them on its own frame), and the host element says what
//! it's doing for the page and the check: `data-stage` (`starting`,
//! `drawn`, or `failed: …`), `data-pictures` (pictures drawn so far) and
//! `data-lit` (channels above zero) and `data-fed` (`engine`, `remote`,
//! `show` or `dark`: what lights it).

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU32, Ordering};

use dioxus::prelude::*;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::closure::Closure;

use crate::feed::{Feed, Lit};
use crate::files::{self, StageReader};

/// The stage's canvas, and the element a `Stage` keeps it in.
const CANVAS: &str = "ignition-stage";
const HOST: &str = "ignition-stage-host";

/// Pictures the renderer has drawn (a system of its, counting).
static PICTURES: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static STARTED: Cell<bool> = const { Cell::new(false) };
    static FAILED: RefCell<Option<String>> = const { RefCell::new(None) };
    static CANVAS_EL: RefCell<Option<web_sys::HtmlCanvasElement>> = const { RefCell::new(None) };
    /// The feed, once the stage runs.
    static FEED: RefCell<Option<Feed>> = const { RefCell::new(None) };
    /// The song's seconds as the page last said (None: no song playing).
    static SONG: Cell<Option<f64>> = const { Cell::new(None) };
    /// Where the song shown is, playing or not, as the page last said.
    static AT: Cell<f64> = const { Cell::new(0.0) };
    /// The venue's name, once read.
    static VENUE_NAME: RefCell<String> = const { RefCell::new(String::new()) };
    /// Whether the holding page says where the song is (its word wins
    /// over this component's prop).
    static HOSTED: Cell<bool> = const { Cell::new(false) };
    /// What lights it, as of the last frame.
    static LIT: Cell<Lit> = const { Cell::new(Lit::Dark) };
}

/// Where the song shown is and whether it plays, as the holding page last said.
pub(crate) fn song_at() -> ignition_engine::At {
    let song = SONG.get();
    ignition_engine::At {
        seconds: song.unwrap_or_else(|| AT.get()),
        playing: song.is_some(),
    }
}

/// The universes the page's own lighting engine writes, once the stage
/// runs: handing them over makes the engine the stage's source.
pub fn use_engine(universes: stage_3d::DmxUniverses) {
    FEED.with(|feed| {
        if let Some(feed) = feed.borrow_mut().as_mut() {
            feed.engine = Some(universes);
        }
    });
}

/// The stage, drawn in this element: `reader` gives its files (Drive's, or
/// the made-up library's), `venue` names the venue, `song` is where the
/// song playing is (seconds; none, no song playing), `remote` a WebSocket
/// carrying a Lights holder's frames.
#[component]
pub fn Stage(
    reader: StageReader,
    #[props(default = files::VENUE.to_owned())] venue: String,
    #[props(default)] song: Option<f64>,
    #[props(default)] remote: Option<String>,
) -> Element {
    if !HOSTED.get() {
        SONG.set(song);
    }
    let mut said = use_signal(|| "Starting the stage…".to_owned());
    use_future(move || {
        let (reader, venue, remote) = (reader.clone(), venue.clone(), remote.clone());
        async move {
            // The host element is in the page once this has rendered.
            gloo_timeout(0).await;
            match show(&reader, &venue).await {
                Ok(()) => {
                    if let Some(url) = remote {
                        listen(&url);
                    }
                    listen_to_host();
                    loop {
                        frame().await;
                        let words = step();
                        if *said.peek() != words {
                            said.set(words);
                        }
                    }
                }
                Err(why) => {
                    mark("data-stage", &format!("failed: {why}"));
                    said.set(why);
                }
            }
        }
    });
    rsx! {
        div { style: "position:absolute; inset:0; display:flex; flex-direction:column; background:#000;",
            div { id: HOST, "data-stage": "starting", style: "position:relative; flex:1 1 0px; min-height:0;" }
            div { "data-stage-said": "", style: "position:absolute; left:10px; bottom:8px; color:#9aa0aa; font:11px system-ui, sans-serif; pointer-events:none;", "{said}" }
        }
    }
}

/// One frame of the feed; the words the tab says.
fn step() -> String {
    let now = web_sys::window()
        .and_then(|window| window.performance())
        .map_or(0.0, |performance| performance.now());
    let (lit, channels) = FEED.with(|feed| {
        let mut feed = feed.borrow_mut();
        let Some(feed) = feed.as_mut() else { return (Lit::Dark, 0) };
        crate::ignition::step(now);
        let lit = feed.step(now, SONG.get());
        let channels: usize = feed
            .stage
            .snapshot()
            .values()
            .map(|levels| levels.iter().filter(|level| **level > 0).count())
            .sum();
        (lit, channels)
    });
    LIT.set(lit);
    let pictures = PICTURES.load(Ordering::Relaxed);
    mark("data-pictures", &pictures.to_string());
    mark("data-lit", &channels.to_string());
    // Where the holding page says the song is, to a tenth of a second.
    mark(
        "data-song",
        &SONG.get().map_or_else(|| "none".to_owned(), |seconds| format!("{seconds:.1}")),
    );
    mark("data-fed", lit.key());
    if pictures > 0 {
        mark("data-stage", "drawn");
    }
    let venue = VENUE_NAME.with(|name| name.borrow().clone());
    format!("{venue} · {}", lit.words())
}

/// Sets an attribute on the host element.
pub(crate) fn mark(name: &str, value: &str) {
    if let Some(host) = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.get_element_by_id(HOST))
    {
        if host.get_attribute(name).as_deref() != Some(value) {
            let _ = host.set_attribute(name, value);
        }
    }
}

/// The canvas in the host element, the stage started the first time.
async fn show(reader: &StageReader, venue: &str) -> Result<(), String> {
    attach()?;
    if let Some(why) = FAILED.with(|failed| failed.borrow().clone()) {
        return Err(why);
    }
    if STARTED.get() {
        return Ok(());
    }
    STARTED.set(true);
    let started = start(reader, venue).await;
    if let Err(why) = &started {
        tracing::warn!(stage.why = %why, "stage-web: the stage is not drawn");
        FAILED.with(|failed| *failed.borrow_mut() = Some(why.clone()));
    }
    started
}

async fn start(reader: &StageReader, venue: &str) -> Result<(), String> {
    webgpu().await?;
    let files = files::load(reader, venue).await?;
    VENUE_NAME.with(|name| *name.borrow_mut() = files.name.clone());
    crate::ignition::keep(venue, files.texts.clone(), files.profile.clone());
    let spend = stage_3d::budget::Spend::on(stage_3d::budget::Screen::Browser);
    let stage = stage_3d::DmxUniverses::new();
    let mut config = stage_3d::VizConfig {
        cameras: files.cameras,
        ..stage_3d::VizConfig::headless(files.venue, 1280, 720)
    };
    if let Some(haze) = files.look.haze {
        config.haze = haze;
    }
    if let Some(stops) = files.look.exposure {
        config.exposure = stops;
    }
    if let Some(ambient) = files.look.ambient {
        config.ambient = ambient;
    }
    if let Some(output) = files.look.output {
        stage_3d::fixture_profile::set_output_scale(output);
    }
    let target = stage_3d::web::WebTarget {
        canvas: format!("#{CANVAS}"),
        assets: assets_url(),
        model: files.model.clone(),
    };
    FEED.with(|feed| *feed.borrow_mut() = Some(Feed::new(stage.clone(), files.recording)));
    stage_3d::web::run_web(config, stage, files.gdtf, spend, &target, |app| {
        app.add_systems(bevy::app::Last, || {
            PICTURES.fetch_add(1, Ordering::Relaxed);
        });
    });
    Ok(())
}

/// Where the stage's own meshes are served: `stage/meshes/` under the app.
fn assets_url() -> String {
    let base = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.base_uri().ok().flatten())
        .unwrap_or_default();
    let base = base.split(['?', '#']).next().unwrap_or_default();
    // The app's folder (`…/studio/`, `…/ignition/`): the stage's page is its `stage/`.
    let folder = base.rfind("/stage/").map_or(base, |at| &base[..=at]);
    format!("{folder}stage/meshes")
}

/// The stage's canvas, made the first time and moved into the host element.
fn attach() -> Result<(), String> {
    let document = web_sys::window().and_then(|window| window.document()).ok_or("no document")?;
    let host = document
        .get_element_by_id(HOST)
        .ok_or("the stage's element is not in the page yet")?;
    let canvas = match CANVAS_EL.with(|canvas| canvas.borrow().clone()) {
        Some(canvas) => canvas,
        None => {
            let canvas: web_sys::HtmlCanvasElement = document
                .create_element("canvas")
                .ok()
                .and_then(|element| element.dyn_into().ok())
                .ok_or("the page would not make a canvas")?;
            canvas.set_id(CANVAS);
            let _ = canvas.set_attribute("style", "width:100%; height:100%; display:block; outline:none; touch-action:none;");
            let _ = canvas.set_attribute("tabindex", "0");
            CANVAS_EL.with(|kept| *kept.borrow_mut() = Some(canvas.clone()));
            canvas
        }
    };
    if canvas.parent_element().as_ref() != Some(&host) {
        host.append_child(&canvas)
            .map_err(|_| "the page would not take the stage's canvas".to_owned())?;
    }
    Ok(())
}

/// A browser with no WebGPU adapter would draw nothing: say why instead.
async fn webgpu() -> Result<(), String> {
    use wasm_bindgen::JsValue;
    const NO_WEBGPU: &str = "This browser has no WebGPU, which the stage needs (Chrome, Edge, Safari 26).";
    const NO_ADAPTER: &str = "This browser has WebGPU but gave no adapter (on Linux, Chrome needs --enable-unsafe-webgpu).";
    let window = web_sys::window().ok_or("no window")?;
    let gpu = js_sys::Reflect::get(&window.navigator(), &JsValue::from_str("gpu")).map_err(|_| NO_WEBGPU.to_owned())?;
    if gpu.is_undefined() || gpu.is_null() {
        return Err(NO_WEBGPU.to_owned());
    }
    let request = js_sys::Reflect::get(&gpu, &JsValue::from_str("requestAdapter"))
        .ok()
        .and_then(|function| function.dyn_into::<js_sys::Function>().ok())
        .ok_or_else(|| NO_WEBGPU.to_owned())?;
    let promise = request
        .call0(&gpu)
        .ok()
        .and_then(|promise| promise.dyn_into::<js_sys::Promise>().ok())
        .ok_or_else(|| NO_ADAPTER.to_owned())?;
    let adapter = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(|_| NO_ADAPTER.to_owned())?;
    if adapter.is_null() || adapter.is_undefined() {
        return Err(NO_ADAPTER.to_owned());
    }
    Ok(())
}

/// A Lights holder's frames over `url`, for the page's life.
fn listen(url: &str) {
    let Ok(socket) = web_sys::WebSocket::new(url) else {
        tracing::warn!(url, "stage-web: the remote's socket didn't open");
        return;
    };
    socket.set_binary_type(web_sys::BinaryType::Arraybuffer);
    let heard = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
        let Ok(buffer) = event.data().dyn_into::<js_sys::ArrayBuffer>() else {
            return;
        };
        let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
        let now = web_sys::window()
            .and_then(|window| window.performance())
            .map_or(0.0, |performance| performance.now());
        FEED.with(|feed| {
            if let Some(feed) = feed.borrow_mut().as_mut() {
                feed.heard(&bytes, now);
            }
        });
    });
    socket.set_onmessage(Some(heard.as_ref().unchecked_ref()));
    // Listened to for the page's life, with the socket.
    heard.forget();
    std::mem::forget(socket);
}

/// What the page that holds this one posts: `{"song": seconds | null, "at":
/// seconds}` (where the song playing is, and where the song shown is), or an `ArrayBuffer` of its lighting
/// engine's universes (the remote's wire).
fn listen_to_host() {
    let heard = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
        let data = event.data();
        if crate::ignition::heard(&data) {
            return;
        }
        if let Ok(buffer) = data.clone().dyn_into::<js_sys::ArrayBuffer>() {
            let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
            let now = web_sys::window()
                .and_then(|window| window.performance())
                .map_or(0.0, |performance| performance.now());
            FEED.with(|feed| {
                if let Some(feed) = feed.borrow_mut().as_mut() {
                    feed.heard_engine(&bytes, now);
                }
            });
            return;
        }
        if let Ok(song) = js_sys::Reflect::get(&data, &"song".into()) {
            if js_sys::Reflect::has(&data, &"song".into()).unwrap_or(false) {
                SONG.set(song.as_f64());
                if let Some(at) = js_sys::Reflect::get(&data, &"at".into()).ok().and_then(|at| at.as_f64()) {
                    AT.set(at);
                }
                HOSTED.set(true);
            }
        }
    });
    if let Some(window) = web_sys::window() {
        let _ = window.add_event_listener_with_callback("message", heard.as_ref().unchecked_ref());
        // Listening now: what was posted before this is lost, so the holding page is told to post again.
        if let Ok(Some(parent)) = window.parent() {
            let message = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&message, &"stage".into(), &"ready".into());
            let _ = parent.post_message(&message, "*");
        }
    }
    heard.forget();
}

/// The next animation frame.
async fn frame() {
    let (done, fired) = futures_channel::oneshot::channel::<()>();
    let once = Closure::once(move || {
        let _ = done.send(());
    });
    match web_sys::window().map(|window| window.request_animation_frame(once.as_ref().unchecked_ref())) {
        Some(Ok(_)) => {
            let _ = fired.await;
        }
        _ => gloo_timeout(33).await,
    }
    drop(once);
}

/// A timer of `ms`.
async fn gloo_timeout(ms: i32) {
    let (done, fired) = futures_channel::oneshot::channel::<()>();
    let once = Closure::once(move || {
        let _ = done.send(());
    });
    if let Some(window) = web_sys::window() {
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(once.as_ref().unchecked_ref(), ms);
    }
    let _ = fired.await;
    drop(once);
}
