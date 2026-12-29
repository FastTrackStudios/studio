//! What a web app asks of its browser page, the same for every app of the
//! family: the deploy's `config.json` beside the page (where Drive's server
//! is, where the sign-in comes back to), the address bar, and a timer.
//! Nowhere but a browser, they answer with nothing (the made-up library).

use serde::Deserialize;

/// The deploy's settings, `config.json` beside the page.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Config {
    /// Drive's API: `/studio/api`.
    pub drive: String,
    /// Where the issuer comes back to (a path): `/studio/auth/callback`. When
    /// the file doesn't say, `<the app's base>/auth/callback`.
    #[serde(default)]
    pub callback: String,
    /// The device relay (`wss://…/devices`): agents reach this page
    /// through it when its owner lets them (docs/mcp/devices.md).
    #[serde(default)]
    pub devices: Option<String>,
    /// The public demo's space on Drive (`/demo`: a live sandbox, no sign-in;
    /// docs/apps.md). None: this site has no demo.
    #[serde(default)]
    pub demo: Option<DemoConfig>,
    /// The account server a browser is put on its person's account at
    /// (docs/devices-and-modes.md, section 12), where it isn't the app's own
    /// domain's; empty: none.
    #[serde(default)]
    pub account: Option<String>,
}

/// The demo's space, and where Drive's API for it is (config.json: a bare
/// space name, or `{"space": …, "api": "/demo/api"}`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum DemoConfig {
    Space(String),
    Where {
        space: String,
        #[serde(default)]
        api: Option<String>,
    },
}

impl DemoConfig {
    #[must_use]
    pub fn space(&self) -> &str {
        match self {
            DemoConfig::Space(space) | DemoConfig::Where { space, .. } => space,
        }
    }

    /// Drive's API for the demo: its own, else the deploy's.
    #[must_use]
    pub fn api<'a>(&'a self, deploy: &'a str) -> &'a str {
        match self {
            DemoConfig::Where { api: Some(api), .. } => api,
            _ => deploy,
        }
    }
}

/// `text` as a `config.json` of an app served under `base` (`/studio`, or ""
/// on a domain of its own). None: it isn't one.
#[must_use]
pub fn parse(text: &str, base: &str) -> Option<Config> {
    let mut config: Config = serde_json::from_str(text).ok()?;
    if config.callback.is_empty() {
        config.callback = format!("{base}/auth/callback");
    }
    Some(config)
}

/// The deploy's `config.json` for an app served under `base`, if it has one
/// (none: the made-up library).
pub async fn config(base: &str) -> Option<Config> {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast as _;
        let window = web_sys::window()?;
        let response = wasm_bindgen_futures::JsFuture::from(window.fetch_with_str(&format!("{base}/config.json")))
            .await
            .ok()?;
        let response: web_sys::Response = response.dyn_into().ok()?;
        if !response.ok() {
            return None;
        }
        let text = wasm_bindgen_futures::JsFuture::from(response.text().ok()?)
            .await
            .ok()?
            .as_string()?;
        parse(&text, base)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = base;
        None
    }
}

/// The page's path and query (without its `?`), as the address bar has them now.
#[must_use]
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

/// Whether `query` (an address's, without its `?`) names `word` as a flag
/// (`fixture` in `?fixture` or `?a=b&fixture`).
#[must_use]
pub fn has_flag(query: &str, word: &str) -> bool {
    query
        .split('&')
        .any(|part| part == word || part.split_once('=').is_some_and(|(name, _)| name == word))
}

/// The page loaded again.
pub fn reload() {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window() {
        // A page that can't reload has nothing to say about it.
        let _ = window.location().reload();
    }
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

#[cfg(test)]
mod tests;
