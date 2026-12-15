//! What the page asks of the browser: its width, today's date, the next
//! frame, and the deploy's `config.json` (where Drive's server is).

use dioxus::prelude::*;

/// Where the page is served: its `Dioxus.toml`'s `base_path` (`/studio`), or "" at the root of a domain of its own.
pub fn app() -> &'static str {
    crate::product::get().base
}

/// The deploy's settings, `config.json` beside the page.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Config {
    /// Drive's API: `/studio/api`.
    pub drive: String,
    /// Where the issuer comes back to (a path): `/studio/auth/callback`.
    #[serde(default = "callback")]
    pub callback: String,
    /// The device relay (`wss://…/devices`): agents reach this page
    /// through it when its owner lets them (docs/mcp/devices.md).
    #[serde(default)]
    pub devices: Option<String>,
    /// The public demo's space on Drive (`/demo`: a live sandbox, no sign-in;
    /// docs/apps.md). None: this site has no demo.
    #[serde(default)]
    pub demo: Option<DemoConfig>,
}

/// The demo's space, and where Drive's API for it is (config.json: a bare
/// space name, or `{"space": …, "api": "/demo/api"}`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(untagged)]
pub enum DemoConfig {
    Space(String),
    Where { space: String, #[serde(default)] api: Option<String> },
}

impl DemoConfig {
    pub fn space(&self) -> &str {
        match self {
            DemoConfig::Space(space) | DemoConfig::Where { space, .. } => space,
        }
    }

    /// Drive's API for the demo: its own, else the deploy's.
    pub fn api<'a>(&'a self, deploy: &'a str) -> &'a str {
        match self {
            DemoConfig::Where { api: Some(api), .. } => api,
            _ => deploy,
        }
    }
}

fn callback() -> String {
    format!("{}/auth/callback", app())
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

/// The page's path and query (without its `?`), as the address bar has them now.
pub fn address() -> (String, String) {
    #[cfg(target_arch = "wasm32")]
    {
        let location = web_sys::window().map(|window| window.location());
        let path = location.as_ref().and_then(|location| location.pathname().ok()).unwrap_or_default();
        let query = location.as_ref().and_then(|location| location.search().ok()).unwrap_or_default();
        (path, query.trim_start_matches('?').to_owned())
    }
    #[cfg(not(target_arch = "wasm32"))]
    (String::new(), String::new())
}

/// The deploy's `config.json`, if it has one (none: the made-up library).
pub async fn config() -> Option<Config> {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast as _;
        let window = web_sys::window()?;
        let response = wasm_bindgen_futures::JsFuture::from(window.fetch_with_str(&format!("{}/config.json", app()))).await.ok()?;
        let response: web_sys::Response = response.dyn_into().ok()?;
        if !response.ok() {
            return None;
        }
        let text = wasm_bindgen_futures::JsFuture::from(response.text().ok()?).await.ok()?.as_string()?;
        serde_json::from_str(&text).ok()
    }
    #[cfg(not(target_arch = "wasm32"))]
    None
}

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

/// The page loaded again (the demo's layer was thrown away).
pub fn reload() {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window() {
        let _ = window.location().reload();
    }
}

/// A panic, on the page: the splash (if it is still up) says "couldn't open", else
/// a notice over the page. A panic stops the page, and the splash would otherwise
/// stay up saying "Opening…" forever.
pub fn show_panic(name: &str, why: &str) {
    #[cfg(target_arch = "wasm32")]
    {
        let why: String = why.chars().take(300).collect();
        let text = format!("{name} couldn't open: it stopped unexpectedly ({why}). Reload to try again.");
        let Some(document) = web_sys::window().and_then(|window| window.document()) else { return };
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

/// Today, in days since 1970 (UTC, as Home says it).
pub fn today_days() -> i64 {
    let ms = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX));
    ms.div_euclid(86_400_000)
}

/// The window's width, logical px, kept as it's resized.
pub fn use_width() -> Signal<f64> {
    let mut width = use_signal(inner_width);
    use_hook(move || {
        #[cfg(target_arch = "wasm32")]
        {
            use wasm_bindgen::JsCast as _;
            // Its component may be gone by the next resize (the listener stays): then nothing to set.
            let resized = wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || {
                if let Ok(mut now) = width.try_write() {
                    *now = inner_width();
                }
            });
            if let Some(window) = web_sys::window() {
                let _ = window.add_event_listener_with_callback("resize", resized.as_ref().unchecked_ref());
            }
            // Listened to for the page's life.
            resized.forget();
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = &mut width;
    });
    width
}

fn inner_width() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window().and_then(|window| window.inner_width().ok()).and_then(|width| width.as_f64()).unwrap_or(1440.0)
    }
    #[cfg(not(target_arch = "wasm32"))]
    1440.0
}

/// `ms` milliseconds, on the page's own timer. (futures-timer's `Delay` reads
/// `std::time`, which a browser's wasm doesn't have: it panics there.)
pub async fn sleep(ms: u32) {
    #[cfg(target_arch = "wasm32")]
    {
        let promise = js_sys::Promise::new(&mut |done, _| {
            if let Some(window) = web_sys::window() {
                let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&done, i32::try_from(ms).unwrap_or(i32::MAX));
            }
        });
        let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
    }
    #[cfg(not(target_arch = "wasm32"))]
    futures_timer::Delay::new(std::time::Duration::from_millis(u64::from(ms))).await;
}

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
                let _ = frame.await;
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
    use super::{Config, home_for};

    #[test]
    fn the_demo_is_a_space_alone_or_with_its_own_api() {
        let bare: Config = serde_json::from_str(r#"{"drive":"/studio/api","demo":"demo"}"#).unwrap();
        let demo = bare.demo.unwrap();
        assert_eq!((demo.space(), demo.api("/studio/api")), ("demo", "/studio/api"));
        let own: Config = serde_json::from_str(r#"{"drive":"/studio/api","callback":"/auth/callback","demo":{"space":"demo","api":"/demo/api"}}"#).unwrap();
        let demo = own.demo.unwrap();
        assert_eq!((demo.space(), demo.api("/studio/api")), ("demo", "/demo/api"));
        let none: Config = serde_json::from_str(r#"{"drive":"/studio/api"}"#).unwrap();
        assert_eq!(none.demo, None);
    }

    #[test]
    fn home_is_a_named_route_on_a_domain_of_its_own_and_the_apps_folder_otherwise() {
        // Never "/": on a subdomain of its own that is the landing page.
        assert_eq!(home_for(""), "/home");
        assert_eq!(home_for("/studio"), "/studio/");
    }
}
