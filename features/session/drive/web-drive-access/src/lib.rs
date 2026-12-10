//! [`DriveAccess`] from a browser: HTTP to the Drive server Studio's page
//! is served beside (`/studio/api` on the same origin), and a WebSocket
//! for changes. The routes and their JSON are `docs/web.md`'s; signed in,
//! the browser's cookie goes with each request, and a share link's token
//! goes as `?share=` (an `<audio>` element can't set headers, so the same
//! form works for media).
//!
//! Only a browser has `fetch`: built for anything else it compiles (the
//! workspace's checks build it natively) and every call says Drive can't be
//! reached.

use drive_access::{ByteRange, DocPath, DriveAccess, DriveError, Listing, OnChange, Org, OrgId, ShareToken, Shared, Subscription};

/// Where Drive's server is, and how this page reaches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebDrive {
    /// The API's root: `/studio/api`, or a whole URL in development.
    base: String,
    /// The share link this page was opened with, if any.
    share: Option<ShareToken>,
}

impl WebDrive {
    /// Drive at `base` (no trailing `/`), opened through `share` if given.
    pub fn new(base: &str, share: Option<ShareToken>) -> WebDrive {
        WebDrive { base: base.trim_end_matches('/').to_owned(), share }
    }

    /// The URL of `route` (beginning `/`), with the share token if there is one.
    pub fn url(&self, route: &str) -> String {
        let joined = format!("{}{route}", self.base);
        match &self.share {
            Some(token) => format!("{joined}{}share={}", if route.contains('?') { '&' } else { '?' }, encode(&token.0)),
            None => joined,
        }
    }

    /// A file's URL: what an `<audio>` or `<img>` is given to stream it
    /// (by HTTP `Range`) instead of reading it whole.
    pub fn file_url(&self, org: &OrgId, path: &DocPath) -> String {
        self.url(&file_route(org, path))
    }
}

/// `/orgs/{org}/files/{path}`, each part encoded.
fn file_route(org: &OrgId, path: &DocPath) -> String {
    let parts: Vec<String> = path.as_str().split('/').map(encode).collect();
    format!("/orgs/{}/files/{}", encode(&org.0), parts.join("/"))
}

/// `text` percent-encoded for one part of a URL path or a query value.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// A body's JSON, read as `T`, or what the server said instead.
fn parsed<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, DriveError> {
    serde_json::from_slice(bytes).map_err(|why| DriveError::Unexpected { why: why.to_string() })
}

/// What a refusal's status and body mean.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code, reason = "only a browser's fetch is refused"))]
fn refused(status: u16, body: &[u8], path: &str) -> DriveError {
    if let Ok(said) = serde_json::from_slice::<DriveError>(body) {
        return said;
    }
    match status {
        401 | 403 => DriveError::Denied,
        404 => DriveError::NotFound { path: path.to_owned() },
        410 => DriveError::Expired,
        other => DriveError::Unexpected { why: format!("status {other}") },
    }
}

impl DriveAccess for WebDrive {
    async fn orgs(&self) -> Result<Vec<Org>, DriveError> {
        parsed(&net::get(&self.url("/orgs"), None, "orgs").await?)
    }

    async fn list(&self, org: &OrgId) -> Result<Listing, DriveError> {
        parsed(&net::get(&self.url(&format!("/orgs/{}/list", encode(&org.0))), None, &org.0).await?)
    }

    async fn read(&self, org: &OrgId, path: &DocPath) -> Result<Vec<u8>, DriveError> {
        net::get(&self.file_url(org, path), None, path.as_str()).await
    }

    async fn range(&self, org: &OrgId, path: &DocPath, range: ByteRange) -> Result<Vec<u8>, DriveError> {
        if range.end <= range.start {
            return Ok(Vec::new());
        }
        net::get(&self.file_url(org, path), Some(range), path.as_str()).await
    }

    fn subscribe(&self, org: &OrgId, changed: OnChange) -> Subscription {
        net::changes(&self.url(&format!("/orgs/{}/changes", encode(&org.0))), changed)
    }

    async fn open_share(&self, token: &ShareToken) -> Result<Shared, DriveError> {
        parsed(&net::get(&format!("{}/share/{}", self.base, encode(&token.0)), None, "share link").await?)
    }
}

#[cfg(target_arch = "wasm32")]
mod net {
    //! `fetch` and `WebSocket`, the browser's.

    use drive_access::{ByteRange, Change, DriveError, OnChange, Subscription};
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen::prelude::Closure;
    use wasm_bindgen_futures::JsFuture;

    fn unreachable(why: wasm_bindgen::JsValue) -> DriveError {
        DriveError::Unreachable { why: why.as_string().unwrap_or_else(|| format!("{why:?}")) }
    }

    /// GET `url` (a `range` of it), its body's bytes, or the refusal.
    pub async fn get(url: &str, range: Option<ByteRange>, path: &str) -> Result<Vec<u8>, DriveError> {
        let init = web_sys::RequestInit::new();
        init.set_method("GET");
        init.set_credentials(web_sys::RequestCredentials::SameOrigin);
        let request = web_sys::Request::new_with_str_and_init(url, &init).map_err(unreachable)?;
        if let Some(range) = range {
            request.headers().set("Range", &format!("bytes={}-{}", range.start, range.end - 1)).map_err(unreachable)?;
        }
        let window = web_sys::window().ok_or_else(|| DriveError::Unreachable { why: "no window".into() })?;
        let response: web_sys::Response = JsFuture::from(window.fetch_with_request(&request)).await.map_err(unreachable)?.dyn_into().map_err(unreachable)?;
        let body = JsFuture::from(response.array_buffer().map_err(unreachable)?).await.map_err(unreachable)?;
        let bytes = js_sys::Uint8Array::new(&body).to_vec();
        match response.status() {
            200..=299 => Ok(bytes),
            // Asked past the end: nothing there.
            416 => Ok(Vec::new()),
            status => Err(super::refused(status, &bytes, path)),
        }
    }

    /// Changes from the WebSocket at `url` (made `ws:`/`wss:` from the
    /// page's own origin), one JSON [`Change`] a message, until dropped.
    pub fn changes(url: &str, mut changed: OnChange) -> Subscription {
        let Some(url) = socket_url(url) else { return Subscription::new(|| {}) };
        let Ok(socket) = web_sys::WebSocket::new(&url) else { return Subscription::new(|| {}) };
        let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            if let Some(text) = event.data().as_string()
                && let Ok(change) = serde_json::from_str::<Change>(&text)
            {
                changed(change);
            }
        });
        socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        Subscription::new(move || {
            socket.set_onmessage(None);
            let _ = socket.close();
            drop(on_message);
        })
    }

    /// `url` as a WebSocket URL: a path is on this page's origin.
    fn socket_url(url: &str) -> Option<String> {
        if let Some(rest) = url.strip_prefix("https://") {
            return Some(format!("wss://{rest}"));
        }
        if let Some(rest) = url.strip_prefix("http://") {
            return Some(format!("ws://{rest}"));
        }
        let location = web_sys::window()?.location();
        let scheme = if location.protocol().ok()? == "https:" { "wss" } else { "ws" };
        Some(format!("{scheme}://{}{url}", location.host().ok()?))
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod net {
    //! Not a browser: no `fetch`.

    use drive_access::{ByteRange, DriveError, OnChange, Subscription};

    fn none() -> DriveError {
        DriveError::Unreachable { why: "only a browser reaches Drive this way".into() }
    }

    pub async fn get(_url: &str, _range: Option<ByteRange>, _path: &str) -> Result<Vec<u8>, DriveError> {
        Err(none())
    }

    pub fn changes(_url: &str, _changed: OnChange) -> Subscription {
        Subscription::new(|| {})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_encode_each_part_and_carry_the_share_token() {
        let drive = WebDrive::new("/studio/api/", Some(ShareToken("ab c".into())));
        let path = DocPath::new("Songs/Paper Boats/Paper Boats.session").unwrap();
        assert_eq!(drive.file_url(&OrgId("cbu".into()), &path), "/studio/api/orgs/cbu/files/Songs/Paper%20Boats/Paper%20Boats.session?share=ab%20c");
        assert_eq!(WebDrive::new("/api", None).url("/orgs"), "/api/orgs");
        assert_eq!(drive.url("/x?y=1"), "/studio/api/x?y=1&share=ab%20c");
    }

    #[test]
    fn a_refusal_is_read_from_its_body_else_its_status() {
        assert_eq!(refused(500, br#"{"error":"expired"}"#, "p"), DriveError::Expired);
        assert_eq!(refused(404, b"nope", "Songs/a"), DriveError::NotFound { path: "Songs/a".into() });
        assert_eq!(refused(403, b"", "p"), DriveError::Denied);
        assert!(matches!(refused(502, b"", "p"), DriveError::Unexpected { .. }));
    }

    #[test]
    fn natively_every_call_says_drive_cant_be_reached() {
        let drive = WebDrive::new("/api", None);
        assert!(matches!(pollster::block_on(drive.orgs()), Err(DriveError::Unreachable { .. })));
    }
}
