//! What the page asks of the browser: its width, today's date, the next
//! frame, and the deploy's `config.json` (where Drive's server is).

use dioxus::prelude::*;

/// Where the page is served: its `Dioxus.toml`'s `base_path` (`/studio`), or "" at the root of a domain of its own.
pub fn app() -> &'static str {
    crate::product::get().base
}

/// The app's own home route, for anywhere the page sends someone "home": the
/// sign-in's return, a link back. On a domain of its own the site's `/` is its
/// landing page, so the app's home is the named route `/home`; Studio, served
/// under `/studio`, is its `/studio/`.
pub fn home() -> String {
    home_for(app())
}

fn home_for(base: &str) -> String {
    if base.is_empty() { "/home".to_owned() } else { format!("{base}/") }
}

/// This page's origin (`https://app.fasttrackstudio.app`).
pub fn origin() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|window| window.location().origin().ok())
            .unwrap_or_default()
    }
    #[cfg(not(target_arch = "wasm32"))]
    String::from("https://app.fasttrackstudio.app")
}

/// The page at `url` in a tab beside this one: in a press, or the browser keeps it closed.
pub fn open_beside(url: &str) {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window() {
        let _ = window.open_with_url_and_target_and_features(url, "_blank", "noopener");
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = url;
}

/// The page's path and query (without its `?`), as the address bar has them now.
pub fn address() -> (String, String) {
    web_page::address()
}

/// What this browser keeps under `key`; none where it keeps nothing (a
/// private window).
#[cfg(feature = "session-pages")]
pub fn stored(key: &str) -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    return web_sys::window()?.local_storage().ok()??.get_item(key).ok()?;
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = key;
        None
    }
}

/// `value` kept under `key`, where this browser keeps anything.
#[cfg(feature = "session-pages")]
pub fn store(key: &str, value: &str) {
    #[cfg(target_arch = "wasm32")]
    if let Some(storage) = web_sys::window().and_then(|window| window.local_storage().ok().flatten()) {
        let _ = storage.set_item(key, value);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (key, value);
}

/// The deploy's `config.json`, if it has one (none: the made-up library).
pub async fn config() -> Option<web_page::Config> {
    web_page::config(app()).await
}

/// The page kept, for when it opens with no network: a service worker
/// (`apps/studio-web/web/service-worker.js`) at the root of the app's own
/// domain, told what this page is made of (all of it was fetched before the
/// worker was there to see it). Not for Studio, which has no domain to itself.
pub fn keep_page() {
    if app().is_empty() {
        document::eval(KEEP_PAGE);
    }
}

const KEEP_PAGE: &str = r#"
    if (!("serviceWorker" in navigator)) return;
    try {
        await navigator.serviceWorker.register("/service-worker.js");
        const { active } = await navigator.serviceWorker.ready;
        const parts = performance.getEntriesByType("resource").map((entry) => entry.name);
        active.postMessage({ parts });
    } catch (why) {
        console.warn("The app won't open without a network: " + why);
    }
"#;

/// `url`'s body as text when it answers well (the demo's status), else none.
pub async fn get_text(url: &str) -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast as _;
        let window = web_sys::window()?;
        let response = wasm_bindgen_futures::JsFuture::from(window.fetch_with_str(url)).await.ok()?;
        let response: web_sys::Response = response.dyn_into().ok()?;
        if !response.ok() {
            return None;
        }
        wasm_bindgen_futures::JsFuture::from(response.text().ok()?).await.ok()?.as_string()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = url;
        None
    }
}

/// `url`'s body when it answers well, else none.
pub async fn get_bytes(url: &str) -> Option<Vec<u8>> {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast as _;
        let window = web_sys::window()?;
        let response = wasm_bindgen_futures::JsFuture::from(window.fetch_with_str(url)).await.ok()?;
        let response: web_sys::Response = response.dyn_into().ok().filter(web_sys::Response::ok)?;
        let body = wasm_bindgen_futures::JsFuture::from(response.array_buffer().ok()?).await.ok()?;
        Some(js_sys::Uint8Array::new(&body).to_vec())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = url;
        None
    }
}

/// The page loaded again (the demo's layer was thrown away).
pub fn reload() {
    web_page::reload();
}

/// A panic, on the page: the splash (if it is still up) says "couldn't open", else
/// a notice over the page. A panic stops the page, and the splash would otherwise
/// stay up saying "Opening…" forever.
pub fn show_panic(name: &str, why: &str) {
    #[cfg(target_arch = "wasm32")]
    {
        let why: String = why.chars().take(300).collect();
        let text = format!("{name} couldn't open: it stopped unexpectedly ({why}). Reload to try again.");
        let Some(document) = web_sys::window().and_then(|window| window.document()) else {
            return;
        };
        if let Ok(Some(splash)) = document.query_selector("[data-opening]") {
            let _ = splash.remove_attribute("data-opening");
            let _ = splash.set_attribute("data-opening-failed", "");
            splash.set_text_content(Some(&text));
            return;
        }
        if let (Ok(notice), Some(body)) = (document.create_element("div"), document.body()) {
            let _ = notice.set_attribute("data-panic", "");
            let _ = notice.set_attribute("role", "alert");
            let _ = notice.set_attribute("style", "position:fixed; left:0; right:0; top:0; z-index:2147483647; background:#7f1d1d; color:#fff; padding:12px 16px; font:14px system-ui, sans-serif;");
            notice.set_text_content(Some(&text));
            let _ = body.append_child(&notice);
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (name, why);
}

/// Today where the page is, in days since 1970.
pub fn today_days() -> i64 {
    let ms = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX));
    #[cfg(target_arch = "wasm32")]
    let west = js_sys::Date::new_0().get_timezone_offset() as i64;
    #[cfg(not(target_arch = "wasm32"))]
    let west = 0;
    (ms - west * 60_000).div_euclid(86_400_000)
}

/// The window's width, logical px, kept as it's resized.
pub fn use_width() -> Signal<f64> {
    use_side(inner_width)
}

/// The page's width, the same way: the window's, or (`keeps_clear`) what a
/// phone's notch leaves of it.
pub fn use_page_width(keeps_clear: bool) -> Signal<f64> {
    use_side(if keeps_clear { clear_width } else { inner_width })
}

/// A finger is what points at this page (a phone, a tablet).
pub fn touched() -> bool {
    matches("(pointer: coarse)")
}

/// The person asked their system, or this browser, for less motion.
pub fn less_motion() -> bool {
    matches("(prefers-reduced-motion: reduce)")
}

/// Whether the media query `asked` holds for this page now.
#[cfg_attr(not(target_arch = "wasm32"), expect(unused_variables, reason = "there's no browser to ask"))]
fn matches(asked: &str) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|window| window.match_media(asked).ok().flatten())
            .is_some_and(|query| query.matches())
    }
    #[cfg(not(target_arch = "wasm32"))]
    false
}

/// This page is an app on an iPhone's or iPad's Home Screen, which keeps its
/// storage apart from the browser's (no other system's says so, nor does it).
pub fn on_home_screen() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window().is_some_and(|window| {
            js_sys::Reflect::get(&window.navigator(), &"standalone".into()).is_ok_and(|alone| alone.as_bool() == Some(true))
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    false
}

/// Its height, the same way.
pub fn use_height() -> Signal<f64> {
    use_side(inner_height)
}

fn use_side(read: fn() -> f64) -> Signal<f64> {
    let mut side = use_signal(read);
    use_hook(move || {
        #[cfg(target_arch = "wasm32")]
        {
            use wasm_bindgen::JsCast as _;
            // Its component may be gone by the next resize (the listener stays): then nothing to set.
            let resized = wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || {
                if let Ok(mut now) = side.try_write() {
                    *now = read();
                }
            });
            if let Some(window) = web_sys::window() {
                let _ = window.add_event_listener_with_callback("resize", resized.as_ref().unchecked_ref());
            }
            // Listened to for the page's life.
            resized.forget();
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = &mut side;
    });
    side
}

fn inner_width() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|window| window.inner_width().ok())
            .and_then(|width| width.as_f64())
            .unwrap_or(1440.0)
    }
    #[cfg(not(target_arch = "wasm32"))]
    1440.0
}

fn clear_width() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        let style = web_sys::window().and_then(|window| {
            let page = window.document()?.document_element()?;
            window.get_computed_style(&page).ok()?
        });
        let side = |name| pixels(&style.as_ref()?.get_property_value(name).ok()?);
        inner_width() - side("--notch-left").unwrap_or(0.0) - side("--notch-right").unwrap_or(0.0)
    }
    #[cfg(not(target_arch = "wasm32"))]
    inner_width()
}

/// A length CSS computed (`59px`), as a number.
#[cfg(any(target_arch = "wasm32", test))]
fn pixels(length: &str) -> Option<f64> {
    length.trim().strip_suffix("px")?.parse().ok()
}

fn inner_height() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|window| window.inner_height().ok())
            .and_then(|height| height.as_f64())
            .unwrap_or(900.0)
    }
    #[cfg(not(target_arch = "wasm32"))]
    900.0
}

/// `pressed` whenever the space bar is, but where one types, for as long as
/// its component is there.
pub fn use_space(pressed: Callback<()>) {
    #[cfg(target_arch = "wasm32")]
    use_keys(move |event, on| {
        let field = on.is_some_and(|on| is_field(on) || on.tag_name() == "SELECT");
        if event.code() != "Space" || event.repeat() || field {
            return false;
        }
        pressed.call(());
        true
    });
    #[cfg(not(target_arch = "wasm32"))]
    let _ = pressed;
}

/// `go` whenever a key goes through the undo (Ctrl or Cmd with Z, and with
/// Shift), for as long as its component is there. Where one types, the keys
/// are the field's.
#[cfg(feature = "session-pages")]
pub fn use_history_keys(go: Callback<project::HistoryAction>) {
    #[cfg(target_arch = "wasm32")]
    {
        let keys = use_hook(view_shell::HistoryKeys::default);
        use_keys(move |event, on| {
            // A slider or a box ticked is an input too, and has no undo of its own.
            let pressed = |on: &web_sys::HtmlElement| {
                matches!(
                    on.get_attribute("type").as_deref(),
                    Some("range" | "checkbox" | "radio" | "button" | "submit" | "color")
                )
            };
            if on.is_some_and(|on| is_field(on) && !pressed(on)) {
                return false;
            }
            let held = key_bindings::Modifiers {
                ctrl: event.ctrl_key(),
                alt: event.alt_key(),
                shift: event.shift_key(),
                meta: event.meta_key(),
            };
            let Some(way) = keys.of(&event.key(), held) else {
                return false;
            };
            go.call(way);
            true
        });
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = go;
}

#[cfg(target_arch = "wasm32")]
fn is_field(on: &web_sys::HtmlElement) -> bool {
    matches!(on.tag_name().as_str(), "INPUT" | "TEXTAREA") || on.is_content_editable()
}

/// Each key gone down in the page, with what has the focus, for as long as the
/// component is there. `heard` says whether it took the key: then it does
/// nothing else (scroll the page, press the button pressed last).
#[cfg(target_arch = "wasm32")]
fn use_keys(mut heard: impl FnMut(&web_sys::KeyboardEvent, Option<&web_sys::HtmlElement>) -> bool + 'static) {
    use wasm_bindgen::JsCast as _;
    type Heard = wasm_bindgen::closure::Closure<dyn FnMut(web_sys::KeyboardEvent)>;
    let heard = use_hook(move || {
        let heard = Heard::new(move |event: web_sys::KeyboardEvent| {
            let on = event.target().and_then(|on| on.dyn_into::<web_sys::HtmlElement>().ok());
            if heard(&event, on.as_ref()) {
                event.prevent_default();
            }
        });
        if let Some(window) = web_sys::window() {
            let _ = window.add_event_listener_with_callback("keydown", heard.as_ref().unchecked_ref());
        }
        std::rc::Rc::new(heard)
    });
    use_drop(move || {
        if let Some(window) = web_sys::window() {
            let _ = window.remove_event_listener_with_callback("keydown", (*heard).as_ref().unchecked_ref());
        }
    });
}

/// `ms` milliseconds, on the page's own timer.
pub async fn sleep(ms: u32) {
    web_page::sleep(ms).await;
}

/// How long a frame is waited for: a tab nobody sees gets none, and the set
/// goes on in it.
#[cfg(target_arch = "wasm32")]
const UNSEEN: std::time::Duration = std::time::Duration::from_millis(250);

/// The next animation frame (a timer where there's none).
pub async fn next_frame() {
    #[cfg(target_arch = "wasm32")]
    {
        let (done, frame) = futures_channel::oneshot::channel::<()>();
        let fired = wasm_bindgen::closure::Closure::once(move || {
            let _ = done.send(());
        });
        use wasm_bindgen::JsCast as _;
        let asked = web_sys::window().map(|window| window.request_animation_frame(fired.as_ref().unchecked_ref()));
        match asked {
            Some(Ok(id)) => {
                // Dropped before the frame (a view unmounted while it
                // waited): the frame is cancelled with the closure, or the
                // browser would call a closure already freed.
                let _asked = Cancel(id);
                let _ = futures_util::future::select(frame, futures_timer::Delay::new(UNSEEN)).await;
            }
            // No frames (a hidden tab): a timer.
            _ => futures_timer::Delay::new(std::time::Duration::from_millis(33)).await,
        }
        drop(fired);
    }
    #[cfg(not(target_arch = "wasm32"))]
    futures_timer::Delay::new(std::time::Duration::from_millis(33)).await;
}

/// An animation frame asked for, cancelled when this is dropped (a frame
/// that already fired cancels nothing).
#[cfg(target_arch = "wasm32")]
struct Cancel(i32);

#[cfg(target_arch = "wasm32")]
impl Drop for Cancel {
    fn drop(&mut self) {
        if let Some(window) = web_sys::window() {
            let _ = window.cancel_animation_frame(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{home_for, pixels};

    #[test]
    fn the_notchs_sides_are_read_as_the_browser_says_them() {
        assert_eq!((pixels(" 59px"), pixels("0px")), (Some(59.0), Some(0.0)));
        assert_eq!(pixels(""), None, "a page without them");
    }

    #[test]
    fn home_is_a_named_route_on_a_domain_of_its_own_and_the_apps_folder_otherwise() {
        // Never "/": on a subdomain of its own that is the landing page.
        assert_eq!(home_for(""), "/home");
        assert_eq!(home_for("/studio"), "/studio/");
    }
}

/// The browser asks before the page is closed or left while `unsaved`: for
/// the page's life. Nowhere but a browser: nothing.
pub fn warn_while(unsaved: impl Fn() -> bool + 'static) {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast as _;
        let warn =
            wasm_bindgen::closure::Closure::<dyn FnMut(web_sys::BeforeUnloadEvent)>::new(move |event: web_sys::BeforeUnloadEvent| {
                if unsaved() {
                    event.prevent_default();
                    event.set_return_value("");
                }
            });
        if let Some(window) = web_sys::window() {
            window.set_onbeforeunload(Some(warn.as_ref().unchecked_ref()));
        }
        warn.forget();
    }
    #[cfg(not(target_arch = "wasm32"))]
    drop(unsaved);
}
