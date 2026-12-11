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
            let resized = wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || width.set(inner_width()));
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
    use super::home_for;

    #[test]
    fn home_is_a_named_route_on_a_domain_of_its_own_and_the_apps_folder_otherwise() {
        // Never "/": on a subdomain of its own that is the landing page.
        assert_eq!(home_for(""), "/home");
        assert_eq!(home_for("/studio"), "/studio/");
    }
}
