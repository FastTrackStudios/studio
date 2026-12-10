//! [`DriveAccess`] from a browser: HTTP to Drive's API on the page's own
//! origin (`/studio/api`), as Drive's `docs/web.md` defines it:
//!
//! | | |
//! |---|---|
//! | [`session`](DriveAccess::session) | `GET /orgs` |
//! | [`list`](DriveAccess::list) | `GET /tree?space=&path=` |
//! | [`read`](DriveAccess::read), [`range`](DriveAccess::range) | `GET /tree/file?space=&path=` (`Range`) |
//! | [`media_url`](DriveAccess::media_url) | `POST /media/sign?space=` `{"hash"}` → `/m/{token}` |
//! | [`subscribe`](DriveAccess::subscribe) | `/tree` polled (Drive's `/sync` socket is next: `docs/web.md`) |
//! | [`open_share`](DriveAccess::open_share) | `GET /s/{space}/{token}/grant`; its files then by `/s/{space}/{token}/file?part=&path=` |
//!
//! Signed in ([`sign_in`]), each request carries the access token as
//! `Authorization: Bearer`, refreshed first when it's about to run out; the
//! `drive_token` cookie goes too (same origin), for plain links.
//!
//! Only a browser has `fetch`: built for anything else it compiles (the
//! workspace's checks build it natively) and every call says Drive can't be
//! reached.

pub mod sign_in;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use drive_access::{
    ByteRange, Change, DocPath, DriveAccess, DriveError, Entry, Level, Listing, OnChange, OrgId, Project, Session, ShareLink, Shared, SharedFile, SignIn, SignedUrl,
    Subscription,
};
use serde::Deserialize;

/// How long before a token runs out it's refreshed, in milliseconds.
const FRESH_MS: f64 = 60_000.0;

/// How often a subscribed folder is listed again, in milliseconds.
pub const POLL_MS: u32 = 5000;

/// Drive's API, and how this page reaches it.
#[derive(Debug, Clone)]
pub struct WebDrive {
    /// The API's root: `/studio/api`, or a whole URL in development.
    base: String,
    /// The share link this page was opened with, and each of its files' part.
    share: Option<(ShareLink, Rc<RefCell<BTreeMap<DocPath, String>>>)>,
}

impl WebDrive {
    /// Drive's API at `base` (no trailing `/`), opened through `share` if given.
    pub fn new(base: &str, share: Option<ShareLink>) -> WebDrive {
        WebDrive { base: base.trim_end_matches('/').to_owned(), share: share.map(|link| (link, Rc::default())) }
    }

    /// The URL of `route` (beginning `/`).
    pub fn url(&self, route: &str) -> String {
        format!("{}{route}", self.base)
    }

    /// Where a file is read: the tree's, or the share link's.
    fn file_route(&self, org: &OrgId, path: &DocPath) -> String {
        match &self.share {
            Some((link, parts)) => {
                let part = parts.borrow().get(path).cloned().unwrap_or_default();
                format!("/s/{}/{}/file?part={}&path={}", encode(&link.org.0), encode(&link.token), encode(&part), encode(path.as_str()))
            }
            None => format!("/tree/file?space={}&path={}", encode(&org.0), encode(path.as_str())),
        }
    }

    fn get(&self, route: &str, range: Option<ByteRange>, what: &str) -> impl Future<Output = Result<Vec<u8>, DriveError>> + 'static {
        let (url, what) = (self.url(route), what.to_owned());
        async move { net::fetch("GET", url, None, range, sign_in::fresh_token(FRESH_MS).await, what).await }
    }
}

/// `text` percent-encoded for a query value or one part of a URL path.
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

/// What a refusal's status means. Drive says `404` for an expired link,
/// as for one it never made.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code, reason = "only a browser's fetch is refused"))]
fn refused(status: u16, what: &str) -> DriveError {
    match status {
        401 | 403 => DriveError::Denied,
        404 => DriveError::NotFound { path: what.to_owned() },
        410 => DriveError::Expired,
        other => DriveError::Unexpected { why: format!("status {other} for {what}") },
    }
}

/// `GET /orgs`, as Drive answers it.
#[derive(Deserialize)]
struct Orgs {
    signed_in: bool,
    #[serde(default)]
    who: Option<String>,
    #[serde(default)]
    orgs: Vec<String>,
    #[serde(default)]
    default: String,
    #[serde(default)]
    auth: Option<SignIn>,
}

impl From<Orgs> for Session {
    fn from(orgs: Orgs) -> Session {
        Session {
            signed_in: orgs.signed_in,
            who: orgs.who.filter(|who| !who.is_empty()),
            orgs: orgs.orgs.into_iter().map(OrgId).collect(),
            default: Some(orgs.default).filter(|org| !org.is_empty()).map(OrgId),
            sign_in: orgs.auth,
        }
    }
}

/// `GET /tree`, as Drive answers it.
#[derive(Deserialize)]
struct Tree {
    entries: Vec<TreeEntry>,
}

#[derive(Deserialize)]
struct TreeEntry {
    logical: String,
    #[serde(default)]
    dir: bool,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    hash: Option<String>,
}

impl From<Tree> for Listing {
    fn from(tree: Tree) -> Listing {
        let entries = tree
            .entries
            .into_iter()
            .filter_map(|entry| Some(Entry { path: DocPath::new(&entry.logical)?, dir: entry.dir, size: entry.size, hash: entry.hash.filter(|hash| !hash.is_empty()) }))
            .collect();
        Listing { entries }
    }
}

/// `GET /s/{space}/{token}/grant`, as Drive answers it.
#[derive(Deserialize)]
struct Grant {
    space: String,
    project: Project,
    level: Level,
    #[serde(default)]
    person: Option<String>,
    #[serde(default)]
    expires: Option<u64>,
    #[serde(default)]
    files: Vec<GrantFile>,
}

#[derive(Deserialize)]
struct GrantFile {
    part: String,
    #[serde(default)]
    label: String,
    path: String,
    #[serde(default)]
    size: u64,
}

impl From<Grant> for Shared {
    fn from(grant: Grant) -> Shared {
        let files = grant
            .files
            .into_iter()
            .filter_map(|file| Some(SharedFile { part: file.part, label: file.label, path: DocPath::new(&file.path)?, size: file.size }))
            .collect();
        Shared {
            org: OrgId(grant.space),
            project: grant.project,
            level: grant.level,
            person: grant.person.filter(|person| !person.is_empty()),
            expires: grant.expires.filter(|at| *at > 0),
            files,
        }
    }
}

/// A share link's files in `folder` (one level), as a listing.
fn shared_listing(files: &BTreeMap<DocPath, String>, sizes: &BTreeMap<DocPath, u64>, folder: Option<&DocPath>) -> Listing {
    let prefix = folder.map(|folder| format!("{}/", folder.as_str())).unwrap_or_default();
    let mut folders = BTreeSet::new();
    let mut entries = Vec::new();
    for path in files.keys() {
        let Some(rest) = path.as_str().strip_prefix(&prefix) else { continue };
        match rest.split_once('/') {
            Some((name, _)) => {
                folders.insert(name.to_owned());
            }
            None => entries.push(Entry { path: path.clone(), dir: false, size: sizes.get(path).copied().unwrap_or(0), hash: None }),
        }
    }
    entries.extend(folders.into_iter().filter_map(|name| Some(Entry { path: DocPath::new(&format!("{prefix}{name}"))?, dir: true, size: 0, hash: None })));
    Listing { entries }
}

/// What changed between two listings of a folder.
fn changes(org: &OrgId, before: &Listing, after: &Listing) -> Vec<Change> {
    let was: BTreeMap<&DocPath, &Option<String>> = before.entries.iter().filter(|entry| !entry.dir).map(|entry| (&entry.path, &entry.hash)).collect();
    let now: BTreeMap<&DocPath, &Option<String>> = after.entries.iter().filter(|entry| !entry.dir).map(|entry| (&entry.path, &entry.hash)).collect();
    let changed = now.iter().filter(|(path, hash)| was.get(*path) != Some(*hash)).map(|(path, hash)| Change { org: org.clone(), path: (*path).clone(), hash: (*hash).clone(), gone: false });
    let gone = was.keys().filter(|path| !now.contains_key(*path)).map(|path| Change { org: org.clone(), path: (*path).clone(), hash: None, gone: true });
    changed.chain(gone).collect()
}

impl DriveAccess for WebDrive {
    async fn session(&self) -> Result<Session, DriveError> {
        Ok(parsed::<Orgs>(&self.get("/orgs", None, "orgs").await?)?.into())
    }

    async fn list(&self, org: &OrgId, folder: Option<&DocPath>) -> Result<Listing, DriveError> {
        if let Some((_, parts)) = &self.share {
            let sizes = BTreeMap::new();
            return Ok(shared_listing(&parts.borrow(), &sizes, folder));
        }
        let path = folder.map_or("", DocPath::as_str);
        let route = format!("/tree?space={}&path={}", encode(&org.0), encode(path));
        Ok(parsed::<Tree>(&self.get(&route, None, path).await?)?.into())
    }

    async fn read(&self, org: &OrgId, path: &DocPath) -> Result<Vec<u8>, DriveError> {
        self.get(&self.file_route(org, path), None, path.as_str()).await
    }

    async fn range(&self, org: &OrgId, path: &DocPath, range: ByteRange) -> Result<Vec<u8>, DriveError> {
        if range.end <= range.start {
            return Ok(Vec::new());
        }
        self.get(&self.file_route(org, path), Some(range), path.as_str()).await
    }

    async fn media_url(&self, org: &OrgId, hash: &str) -> Result<SignedUrl, DriveError> {
        let body = serde_json::json!({ "hash": hash }).to_string();
        let url = self.url(&format!("/media/sign?space={}", encode(&org.0)));
        let signed: SignedUrl = parsed(&net::fetch("POST", url, Some(body), None, sign_in::fresh_token(FRESH_MS).await, hash.to_owned()).await?)?;
        // Drive's URL is relative to its API's base.
        let url = if signed.url.starts_with('/') { self.url(&signed.url) } else { signed.url };
        Ok(SignedUrl { url, ..signed })
    }

    fn subscribe(&self, org: &OrgId, folder: &DocPath, mut changed: OnChange) -> Subscription {
        let (drive, org, folder) = (self.clone(), org.clone(), folder.clone());
        let told_org = org.clone();
        let mut last: Option<Listing> = None;
        net::every(POLL_MS, move || {
            let (drive, org, folder) = (drive.clone(), org.clone(), folder.clone());
            async move { drive.list(&org, Some(&folder)).await.ok() }
        }, move |listing: Option<Listing>| {
            let Some(listing) = listing else { return };
            if let Some(before) = &last {
                for change in changes(&told_org, before, &listing) {
                    changed(change);
                }
            }
            last = Some(listing);
        })
    }

    async fn open_share(&self, link: &ShareLink) -> Result<Shared, DriveError> {
        let route = format!("/s/{}/{}/grant", encode(&link.org.0), encode(&link.token));
        let shared: Shared = parsed::<Grant>(&self.get(&route, None, "share link").await?)?.into();
        if let Some((mine, parts)) = &self.share
            && mine == link
        {
            *parts.borrow_mut() = shared.files.iter().map(|file| (file.path.clone(), file.part.clone())).collect();
        }
        Ok(shared)
    }
}

#[cfg(target_arch = "wasm32")]
mod net {
    //! `fetch` and timers, the browser's.

    use std::cell::Cell;
    use std::future::Future;
    use std::rc::Rc;

    use drive_access::{ByteRange, DriveError, Subscription};
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen_futures::JsFuture;

    fn unreachable(why: wasm_bindgen::JsValue) -> DriveError {
        DriveError::Unreachable { why: why.as_string().unwrap_or_else(|| format!("{why:?}")) }
    }

    /// `method` `url` (a `range` of it, a JSON `body`), its body's bytes, or the refusal.
    pub async fn fetch(method: &str, url: String, body: Option<String>, range: Option<ByteRange>, bearer: Option<String>, what: String) -> Result<Vec<u8>, DriveError> {
        let init = web_sys::RequestInit::new();
        init.set_method(method);
        init.set_credentials(web_sys::RequestCredentials::SameOrigin);
        if let Some(body) = &body {
            init.set_body(&wasm_bindgen::JsValue::from_str(body));
        }
        let request = web_sys::Request::new_with_str_and_init(&url, &init).map_err(unreachable)?;
        let headers = request.headers();
        if let Some(range) = range {
            headers.set("Range", &format!("bytes={}-{}", range.start, range.end - 1)).map_err(unreachable)?;
        }
        if body.is_some() {
            headers.set("Content-Type", "application/json").map_err(unreachable)?;
        }
        if let Some(token) = bearer {
            headers.set("Authorization", &format!("Bearer {token}")).map_err(unreachable)?;
        }
        let window = web_sys::window().ok_or_else(|| DriveError::Unreachable { why: "no window".into() })?;
        let response: web_sys::Response = JsFuture::from(window.fetch_with_request(&request)).await.map_err(unreachable)?.dyn_into().map_err(unreachable)?;
        let status = response.status();
        // Asked past the end: nothing there.
        if status == 416 {
            return Ok(Vec::new());
        }
        if !(200..=299).contains(&status) {
            return Err(super::refused(status, &what));
        }
        let body = JsFuture::from(response.array_buffer().map_err(unreachable)?).await.map_err(unreachable)?;
        Ok(js_sys::Uint8Array::new(&body).to_vec())
    }

    /// `ms` milliseconds, on the page's timer.
    async fn sleep(ms: u32) {
        let promise = js_sys::Promise::new(&mut |done, _| {
            if let Some(window) = web_sys::window() {
                let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&done, ms as i32);
            }
        });
        let _ = JsFuture::from(promise).await;
    }

    /// `ask` now and every `ms` after, each answer to `told`, until dropped.
    pub fn every<T: 'static, F: Future<Output = T> + 'static>(ms: u32, ask: impl Fn() -> F + 'static, mut told: impl FnMut(T) + 'static) -> Subscription {
        let stopped = Rc::new(Cell::new(false));
        let running = stopped.clone();
        wasm_bindgen_futures::spawn_local(async move {
            while !running.get() {
                let answer = ask().await;
                if running.get() {
                    break;
                }
                told(answer);
                sleep(ms).await;
            }
        });
        Subscription::new(move || stopped.set(true))
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod net {
    //! Not a browser: no `fetch`.

    use std::future::Future;

    use drive_access::{ByteRange, DriveError, Subscription};

    pub async fn fetch(_method: &str, _url: String, _body: Option<String>, _range: Option<ByteRange>, _bearer: Option<String>, _what: String) -> Result<Vec<u8>, DriveError> {
        Err(DriveError::Unreachable { why: "only a browser reaches Drive this way".into() })
    }

    pub fn every<T: 'static, F: Future<Output = T> + 'static>(_ms: u32, _ask: impl Fn() -> F + 'static, _told: impl FnMut(T) + 'static) -> Subscription {
        Subscription::new(|| {})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_are_drives_and_encode_their_values() {
        let drive = WebDrive::new("/studio/api/", None);
        let path = DocPath::new("Studio/Songs/Paper Boats/Paper Boats.session").unwrap();
        assert_eq!(drive.file_route(&OrgId("cbu".into()), &path), "/tree/file?space=cbu&path=Studio%2FSongs%2FPaper%20Boats%2FPaper%20Boats.session");
        assert_eq!(drive.url("/orgs"), "/studio/api/orgs");
        let link = ShareLink { org: OrgId("cbu".into()), token: "t k".into() };
        let shared = WebDrive::new("/api", Some(link));
        assert_eq!(shared.file_route(&OrgId("cbu".into()), &path), "/s/cbu/t%20k/file?part=&path=Studio%2FSongs%2FPaper%20Boats%2FPaper%20Boats.session");
    }

    #[test]
    fn drives_answers_read_as_the_contracts() {
        let session: Session = serde_json::from_str::<Orgs>(r#"{"signed_in":true,"who":"ava","auth":{"issuer":"https://auth.x","client_id":"drive"},"default":"cbu","orgs":["cbu","fts"]}"#).unwrap().into();
        assert_eq!((session.orgs.len(), session.default), (2, Some(OrgId("cbu".into()))));
        assert_eq!(session.sign_in.unwrap().client_id, "drive");
        let out: Session = serde_json::from_str::<Orgs>(r#"{"signed_in":false,"auth":null,"orgs":[],"default":""}"#).unwrap().into();
        assert_eq!((out.signed_in, out.default, out.sign_in), (false, None, None));
        let listing: Listing = serde_json::from_str::<Tree>(
            r#"{"path":"Studio","place":"tree","entries":[{"source":"tree","name":"Songs","dir":true,"logical":"Studio/Songs"},{"source":"tree","name":"a.setlist","dir":false,"size":3,"mtime":1,"hash":"","id":"1@2","logical":"Studio/a.setlist"}]}"#,
        )
        .unwrap()
        .into();
        assert_eq!(listing.entries[0].dir, true);
        assert_eq!((listing.entries[1].size, &listing.entries[1].hash), (3, &None));
        let shared: Shared = serde_json::from_str::<Grant>(
            r#"{"space":"cbu","project":{"id":"p","name":"Recital"},"level":"comment","person":"","kinds":[],"download":true,"comments":true,"expires":null,"files":[{"part":"set","label":"Set","path":"Setlists/R.setlist","name":"R.setlist","size":9,"mtime":0}]}"#,
        )
        .unwrap()
        .into();
        assert_eq!((shared.level, shared.person, shared.files[0].part.as_str()), (Level::Comment, None, "set"));
    }

    #[test]
    fn a_polled_folder_tells_what_changed_and_what_went() {
        let org = OrgId("o".into());
        let entry = |path: &str, hash: &str| Entry { path: DocPath::new(path).unwrap(), dir: false, size: 1, hash: Some(hash.into()) };
        let before = Listing { entries: vec![entry("S/a", "1"), entry("S/b", "1")] };
        let after = Listing { entries: vec![entry("S/a", "2"), entry("S/c", "1")] };
        let told: Vec<(String, bool)> = changes(&org, &before, &after).into_iter().map(|change| (change.path.0, change.gone)).collect();
        assert_eq!(told, vec![("S/a".into(), false), ("S/c".into(), false), ("S/b".into(), true)]);
    }

    #[test]
    fn a_share_lists_its_files_by_folder() {
        let files: BTreeMap<DocPath, String> = [("Setlists/R.setlist", "set"), ("Songs/A/A.song", "set")].into_iter().map(|(path, part)| (DocPath::new(path).unwrap(), part.to_owned())).collect();
        let top = shared_listing(&files, &BTreeMap::new(), None);
        assert!(top.entries.iter().all(|entry| entry.dir));
        let songs = shared_listing(&files, &BTreeMap::new(), DocPath::new("Songs").as_ref());
        assert_eq!(songs.entries[0].path.as_str(), "Songs/A");
    }

    #[test]
    fn natively_every_call_says_drive_cant_be_reached() {
        let drive = WebDrive::new("/api", None);
        assert!(matches!(pollster::block_on(drive.session()), Err(DriveError::Unreachable { .. })));
    }
}
