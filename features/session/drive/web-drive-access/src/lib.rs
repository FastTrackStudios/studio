//! [`DriveAccess`] from a browser: HTTP to Drive's API on the page's own
//! origin (`/studio/api`), as Drive's `docs/web.md` defines it:
//!
//! | | |
//! |---|---|
//! | [`session`](DriveAccess::session) | `GET /orgs` |
//! | [`list`](DriveAccess::list) | `GET /tree?space=&path=` |
//! | [`read`](DriveAccess::read), [`range`](DriveAccess::range) | `GET /tree/file?space=&path=` (`Range`) |
//! | [`media_url`](DriveAccess::media_url) | `POST /media/sign?space=` `{"hash"}` → `/m/{token}` |
//! | [`subscribe`](DriveAccess::subscribe) | the org's tree document (`{org}/drive:files`) over `/sync` (`drive-client`); a share link's folder polled |
//! | [`write`](DriveAccess::write) | `PUT /blobs/{hash}`, then the file's hash set in the tree document over `/sync` ([`tree`]) |
//! | [`open_share`](DriveAccess::open_share) | `GET /s/{space}/{token}/grant`; its files then by `/s/{space}/{token}/file?part=&path=` |
//! | [`comments`](DriveAccess::comments), [`comment`](DriveAccess::comment) | `GET`, `POST /s/{space}/{token}/comments` |
//! | [`projects`](DriveAccess::projects), [`create_project`](DriveAccess::create_project), [`set_parts`](DriveAccess::set_parts), [`link_doc`](DriveAccess::link_doc), [`create_share`](DriveAccess::create_share), [`shares`](DriveAccess::shares), [`remove_share`](DriveAccess::remove_share) | the org's registry document (`{org}/drive:space`) over `/sync`, read and written with Drive's `drive_files::projects` ([`space`]); signed in only |
//!
//! Signed in ([`sign_in`]), each request carries the access token as
//! `Authorization: Bearer`, refreshed first when it's about to run out; the
//! `drive_token` cookie goes too (same origin), for plain links.
//!
//! An app with no page (a desktop or a phone build) reaches Drive the same
//! way, once it has said how it keeps its sign-in and runs its work
//! ([`native`]); until then every call says Drive can't be reached.

mod live;
#[cfg(not(target_arch = "wasm32"))]
pub mod native;
pub mod sign_in;
pub mod space;
pub mod tree;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use drive_access::{
    ByteRange, Change, Comment, DocPath, DriveAccess, DriveError, Entry, Level, Listing, OnChange, OrgId, Project, ProjectInfo, Session,
    ShareInfo, ShareLink, ShareRequest, Shared, SharedFile, SignIn, SignedUrl, Subscription,
};
use serde::Deserialize;

/// Each of a shared page's files, by path, and the part of the share link it is.
type FileParts = Rc<RefCell<BTreeMap<DocPath, String>>>;

/// How long before a token runs out it's refreshed, in milliseconds.
const FRESH_MS: f64 = 60_000.0;

/// How often a share link's subscribed folder is listed again, in
/// milliseconds (a signed-in page is told over `/sync` instead).
pub const POLL_MS: u32 = 5000;

/// What someone in an org's tree said of themselves (presence), or, with no
/// `json`, that they left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    pub peer: u64,
    pub json: Option<String>,
}

/// What happens to a page in a document others are in too ([`WebDrive::meet`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Met {
    /// The node has let the page in: at first, and after each cut.
    There,
    /// The connection was cut: nobody is heard until it is back.
    Cut,
    /// Someone said something, or left.
    Heard(Heard),
}

/// This page among everyone else in a document ([`WebDrive::crowd`], [`WebDrive::meet`]).
/// Dropping it stops listening.
pub struct Crowd {
    say: Rc<dyn Fn(String)>,
    _listening: Subscription,
}

impl Crowd {
    /// Say `json` of this page to the others (replacing what it said before).
    pub fn say(&self, json: String) {
        (self.say)(json);
    }
}

/// Drive's API, and how this page reaches it.
#[derive(Debug, Clone)]
pub struct WebDrive {
    /// The API's root: `/studio/api`, or a whole URL in development.
    base: String,
    /// The share link this page was opened with, and each of its files' part.
    share: Option<(ShareLink, FileParts)>,
    /// Never sends the page's sign-in (the public demo: everyone is a guest, whoever is signed in here).
    anonymous: bool,
    /// Whose page this is, from its first [`DriveAccess::session`] on: what is
    /// read and written here is theirs, whoever signs in in another tab.
    whose: Rc<RefCell<Option<Whose>>>,
    /// The sign-in here as the page opened.
    began: Option<String>,
    /// Drive's `/sync`, once something needs it.
    live: Rc<RefCell<Option<live::Live>>>,
    /// The node said it lets share links' holders in where people meet.
    meets: Rc<std::cell::Cell<Option<bool>>>,
}

/// How long until a page whose sign-in ran out tries again to hear of changes.
const SIGNED_OUT_WAIT_MS: u32 = 5_000;

impl WebDrive {
    /// Drive's API at `base` (no trailing `/`), opened through `share` if given.
    pub fn new(base: &str, share: Option<ShareLink>) -> WebDrive {
        WebDrive {
            base: base.trim_end_matches('/').to_owned(),
            share: share.map(|link| (link, Rc::default())),
            anonymous: false,
            whose: Rc::default(),
            began: sign_in::signed_in(),
            live: Rc::default(),
            meets: Rc::default(),
        }
    }

    /// Drive's API at `base` as a guest: no sign-in is sent, whoever is signed in
    /// on this page (the public demo's sandbox takes anyone).
    pub fn anonymous(base: &str) -> WebDrive {
        WebDrive {
            anonymous: true,
            ..WebDrive::new(base, None)
        }
    }

    /// Drive for whoever opened `link`, whoever is signed in on this device:
    /// their sign-in is neither used nor renewed.
    #[must_use]
    pub fn by_link(base: &str, link: ShareLink) -> WebDrive {
        WebDrive {
            anonymous: true,
            ..WebDrive::new(base, Some(link))
        }
    }

    /// The page's token, unless this drive is a guest's.
    ///
    /// # Errors
    ///
    /// [`DriveError::SignedOut`]: the sign-in kept is another person's by now.
    async fn token(&self) -> Result<Option<String>, DriveError> {
        if self.anonymous {
            return Ok(None);
        }
        let Some(fresh) = sign_in::fresh(FRESH_MS).await else {
            return Ok(None);
        };
        let whose = self.whose.borrow().clone();
        // Opened with no network, for the sign-in here then: nobody else's.
        // (A share link opens to anyone.)
        if whose.is_none() && self.share.is_none() && self.began.as_ref().is_some_and(|began| *began != fresh.sign_in) {
            return Err(DriveError::SignedOut);
        }
        if let Some(whose) = whose.filter(|whose| whose.sign_in != fresh.sign_in) {
            let session = self.session_of(Some(fresh.token.clone())).await?;
            if !whose.is(&session) {
                return Err(DriveError::SignedOut);
            }
            *self.whose.borrow_mut() = Some(Whose {
                sign_in: fresh.sign_in,
                who: session.who,
            });
        }
        Ok(Some(fresh.token))
    }

    /// `path` is `hash` on Drive itself, asked of it: a page whose browser has
    /// no room for Drive's copy isn't told what became of its write.
    async fn on_drive(&self, org: &OrgId, path: &DocPath, hash: &str) -> Result<(), DriveError> {
        let folder = path.as_str().rsplit_once('/').and_then(|(folder, _)| DocPath::new(folder));
        for wait in [0, 500, 2000] {
            drive_client::sleep(wait).await;
            let listing = self.list(org, folder.as_ref()).await?;
            if listing
                .entries
                .iter()
                .any(|entry| entry.path == *path && entry.hash.as_deref() == Some(hash))
            {
                return Ok(());
            }
        }
        Err(DriveError::Unreachable {
            why: format!("Drive doesn't have {} as it is here yet", path.as_str()),
        })
    }

    async fn session_of(&self, token: Option<String>) -> Result<Session, DriveError> {
        let orgs = net::fetch("GET", self.url("/orgs"), None, None, token, "orgs".to_owned()).await?;
        let orgs = parsed::<Orgs>(&orgs)?;
        self.meets.set(Some(orgs.meets));
        Ok(orgs.into())
    }

    /// Drive's `/sync`, connected the first time it's asked for, with the
    /// page's token (the newest, each time).
    async fn live(&self) -> Result<live::Live, DriveError> {
        if !net::started() {
            return Err(DriveError::Unreachable {
                why: "this app hasn't said how it reaches Drive".into(),
            });
        }
        // A link's guest is let in by the link.
        let token = match &self.share {
            Some((link, _)) if self.anonymous => Some(format!("link:{}:{}", link.org.0, link.token)),
            _ => self.token().await?,
        };
        if let Some(live) = self.live.borrow().clone() {
            live.set_token(token);
            return Ok(live);
        }
        let live = live::Live::connect(sync_url(&self.base, &net::origin()), token);
        *self.live.borrow_mut() = Some(live.clone());
        Ok(live)
    }

    /// Whether a share link's holder may [`meet`](WebDrive::meet) whoever has
    /// the link's files open: as the node last said, or asked now. None: it
    /// can't be asked.
    pub async fn meets_guests(&self) -> Option<bool> {
        if self.meets.get().is_none() {
            let _ = self.session().await;
        }
        self.meets.get()
    }

    /// Whoever was signed in has left: nothing more is asked of Drive for
    /// them, and `orgs`' documents are let go of, so what this device keeps
    /// of them can be taken away. Asked again for them,
    /// once they have signed in again, it connects anew.
    pub fn leave(&self, orgs: &[OrgId]) {
        if let Some(live) = self.live.borrow_mut().take() {
            live.leave(orgs);
        }
    }

    /// A share link's part for `path`, and the link.
    fn shared_part(&self, link: &ShareLink, path: &DocPath) -> String {
        match &self.share {
            Some((mine, parts)) if mine == link => parts.borrow().get(path).cloned().unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// The URL of `route` (beginning `/`).
    pub fn url(&self, route: &str) -> String {
        format!("{}{route}", self.base)
    }

    /// Everyone else in `org`'s tree, live: each thing one says of themselves
    /// (or that they left) is `heard`; what this page says goes through the
    /// [`Crowd`]. Presence only: never stored (the demo's shared transport).
    pub fn crowd(&self, org: &OrgId, mut heard: impl FnMut(Heard) + 'static) -> Crowd {
        self.meet(&format!("{}/drive:files", org.0), move |met| {
            if let Met::Heard(said) = met {
                heard(said);
            }
        })
    }

    /// Everyone else who has the document `doc_id` open, live, and this page's
    /// own connection to it: each thing `met` is told. The document may be one
    /// that holds nothing, a place to meet.
    pub fn meet(&self, doc_id: &str, met: impl FnMut(Met) + 'static) -> Crowd {
        let (drive, doc) = (self.clone(), doc_id.to_owned());
        let held: Rc<RefCell<Option<Subscription>>> = Rc::default();
        let (holding, stopped) = (held.clone(), Rc::new(std::cell::Cell::new(false)));
        let stopping = stopped.clone();
        let (again, mut met) = (drive.clone(), met);
        let told: Box<dyn FnMut(Met)> = Box::new(move |now| {
            if now == Met::Cut {
                // Its sign-in may have run out: the next connection has a fresh one.
                let drive = again.clone();
                net::spawn(async move { drop(drive.live().await) });
            }
            met(now);
        });
        let saying = (drive.clone(), doc.clone());
        net::spawn(async move {
            let live = loop {
                if let Ok(live) = drive.live().await {
                    break live;
                }
                // Nobody signed in just now: once they are, it is heard again.
                drive_client::sleep(SIGNED_OUT_WAIT_MS).await;
                if stopping.get() {
                    return;
                }
            };
            if !stopping.get() {
                *holding.borrow_mut() = Some(live.listen(&doc, told));
            }
        });
        // At once where there is a connection, so what's said stays in order;
        // before there is one nobody would hear it.
        let say: Rc<dyn Fn(String)> = Rc::new(move |json| {
            let (drive, doc) = &saying;
            let live = drive.live.borrow().clone();
            if let Some(live) = live {
                live.say(doc, json);
            }
        });
        Crowd {
            say,
            _listening: Subscription::new(move || {
                stopped.set(true);
                held.borrow_mut().take();
            }),
        }
    }

    /// Where a file is read: the tree's, or the share link's.
    fn file_route(&self, org: &OrgId, path: &DocPath) -> String {
        match &self.share {
            Some((link, parts)) => {
                let part = parts.borrow().get(path).cloned().unwrap_or_default();
                format!(
                    "/s/{}/{}/file?part={}&path={}",
                    encode(&link.org.0),
                    encode(&link.token),
                    encode(&part),
                    encode(path.as_str())
                )
            }
            None => format!("/tree/file?space={}&path={}", encode(&org.0), encode(path.as_str())),
        }
    }

    fn get(&self, route: &str, range: Option<ByteRange>, what: &str) -> impl Future<Output = Result<Vec<u8>, DriveError>> + 'static {
        let (url, what, drive) = (self.url(route), what.to_owned(), self.clone());
        async move { net::fetch("GET", url, None, range, drive.token().await?, what).await }
    }

    /// `method` `route` with a JSON `body`, its answer's bytes.
    fn send_json(
        &self,
        method: &'static str,
        route: &str,
        body: String,
        what: &str,
    ) -> impl Future<Output = Result<Vec<u8>, DriveError>> + 'static {
        let (url, what, drive) = (self.url(route), what.to_owned(), self.clone());
        async move {
            net::fetch(
                method,
                url,
                Some((body.into_bytes(), "application/json")),
                None,
                drive.token().await?,
                what,
            )
            .await
        }
    }
}

/// Drive's `/sync` beside its API at `base` (`/studio/api` on the page
/// `page`'s origin, or a whole URL), as a WebSocket URL.
pub fn sync_url(base: &str, page: &str) -> String {
    let whole = if base.starts_with("http://") || base.starts_with("https://") {
        base.to_owned()
    } else {
        format!("{}{base}", page.trim_end_matches('/'))
    };
    let socket = whole.replacen("https://", "wss://", 1).replacen("http://", "ws://", 1);
    format!("{}/sync", socket.trim_end_matches('/'))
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
        401 => DriveError::SignedOut,
        403 => DriveError::Denied,
        404 => DriveError::NotFound { path: what.to_owned() },
        410 => DriveError::Expired,
        409 => DriveError::Conflict {
            path: what.to_owned(),
            now: None,
        },
        // A server busy or down, or the proxy before it: there again soon.
        429 | 500..=599 => DriveError::Unreachable {
            why: format!("status {status} for {what}"),
        },
        other => DriveError::Unexpected {
            why: format!("status {other} for {what}"),
        },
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
    #[serde(default)]
    meets: bool,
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
            .filter_map(|entry| {
                Some(Entry {
                    path: DocPath::new(&entry.logical)?,
                    dir: entry.dir,
                    size: entry.size,
                    hash: entry.hash.filter(|hash| !hash.is_empty()),
                })
            })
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
    /// ms since the epoch; 0 or none: never.
    #[serde(default)]
    expires: Option<i64>,
    #[serde(default)]
    meets: bool,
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
            .filter_map(|file| {
                Some(SharedFile {
                    part: file.part,
                    label: file.label,
                    path: DocPath::new(&file.path)?,
                    size: file.size,
                })
            })
            .collect();
        Shared {
            org: OrgId(grant.space),
            project: grant.project,
            level: grant.level,
            person: grant.person.filter(|person| !person.is_empty()),
            // Drive's grant says ms; the contract seconds.
            expires: grant.expires.and_then(space::expiry_secs),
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
        let Some(rest) = path.as_str().strip_prefix(&prefix) else {
            continue;
        };
        match rest.split_once('/') {
            Some((name, _)) => {
                folders.insert(name.to_owned());
            }
            None => entries.push(Entry {
                path: path.clone(),
                dir: false,
                size: sizes.get(path).copied().unwrap_or(0),
                hash: None,
            }),
        }
    }
    entries.extend(folders.into_iter().filter_map(|name| {
        Some(Entry {
            path: DocPath::new(&format!("{prefix}{name}"))?,
            dir: true,
            size: 0,
            hash: None,
        })
    }));
    Listing { entries }
}

/// What changed between two listings of a folder.
fn changes(org: &OrgId, before: &Listing, after: &Listing) -> Vec<Change> {
    let was: BTreeMap<&DocPath, &Option<String>> = before
        .entries
        .iter()
        .filter(|entry| !entry.dir)
        .map(|entry| (&entry.path, &entry.hash))
        .collect();
    let now: BTreeMap<&DocPath, &Option<String>> = after
        .entries
        .iter()
        .filter(|entry| !entry.dir)
        .map(|entry| (&entry.path, &entry.hash))
        .collect();
    let changed = now
        .iter()
        .filter(|(path, hash)| was.get(*path) != Some(*hash))
        .map(|(path, hash)| Change {
            org: org.clone(),
            path: (*path).clone(),
            hash: (*hash).clone(),
            gone: false,
        });
    let gone = was.keys().filter(|path| !now.contains_key(*path)).map(|path| Change {
        org: org.clone(),
        path: (*path).clone(),
        hash: None,
        gone: true,
    });
    changed.chain(gone).collect()
}

/// The person a page is open for, and the sign-in last known to be theirs.
#[derive(Debug, Clone, PartialEq)]
struct Whose {
    sign_in: String,
    who: Option<String>,
}

impl Whose {
    /// Whether `session` is the same person's.
    fn is(&self, session: &Session) -> bool {
        session.signed_in && session.who == self.who
    }
}

impl DriveAccess for WebDrive {
    async fn session(&self) -> Result<Session, DriveError> {
        let fresh = match self.anonymous {
            true => None,
            false => sign_in::fresh(FRESH_MS).await,
        };
        let session = self.session_of(fresh.as_ref().map(|fresh| fresh.token.clone())).await?;
        if let Some(fresh) = fresh.filter(|_| session.signed_in) {
            self.whose.borrow_mut().get_or_insert(Whose {
                sign_in: fresh.sign_in,
                who: session.who.clone(),
            });
        }
        Ok(session)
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

    fn hash_of(&self, bytes: &[u8]) -> String {
        tree::hash_of(bytes)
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
        let signed: SignedUrl = parsed(
            &net::fetch(
                "POST",
                url,
                Some((body.into_bytes(), "application/json")),
                None,
                self.token().await?,
                hash.to_owned(),
            )
            .await?,
        )?;
        // Drive's URL is relative to its API's base.
        let url = if signed.url.starts_with('/') {
            self.url(&signed.url)
        } else {
            signed.url
        };
        Ok(SignedUrl { url, ..signed })
    }

    async fn open_share(&self, link: &ShareLink) -> Result<Shared, DriveError> {
        self.open_share_here(link).await
    }

    fn subscribe(&self, org: &OrgId, folder: &DocPath, changed: OnChange) -> Subscription {
        // Signed in: told over /sync as any device changes the tree.
        if self.share.is_none() {
            let (drive, org, folder) = (self.clone(), org.clone(), folder.clone());
            let held: Rc<RefCell<Option<(Subscription, Subscription)>>> = Rc::default();
            let stopped = Rc::new(std::cell::Cell::new(false));
            let (holding, stopping) = (held.clone(), stopped.clone());
            net::spawn(async move {
                let live = loop {
                    if let Ok(live) = drive.live().await {
                        break live;
                    }
                    // Nobody signed in just now: once they are, it is heard again.
                    drive_client::sleep(SIGNED_OUT_WAIT_MS).await;
                    if stopping.get() {
                        return;
                    }
                };
                if !stopping.get() {
                    // The node cuts a connection as its sign-in runs out: the
                    // next has a fresh one, or changes are heard no more.
                    let (cut, renewing) = (live.clone(), Rc::new(std::cell::Cell::new(false)));
                    let connection = live.connection(Box::new(move |met| {
                        if met != Met::Cut || renewing.replace(true) {
                            return;
                        }
                        let (drive, live) = (drive.clone(), cut.clone());
                        let (stopping, renewing) = (stopping.clone(), renewing.clone());
                        net::spawn(async move {
                            while !live.is_there() && !stopping.get() {
                                drop(drive.live().await);
                                drive_client::sleep(SIGNED_OUT_WAIT_MS).await;
                            }
                            renewing.set(false);
                        });
                    }));
                    *holding.borrow_mut() = Some((live.subscribe(&org, &folder, changed), connection));
                }
            });
            return Subscription::new(move || {
                stopped.set(true);
                held.borrow_mut().take();
            });
        }
        self.poll(org, folder, changed)
    }

    async fn write(&self, org: &OrgId, path: &DocPath, bytes: Vec<u8>, base: Option<&str>) -> Result<String, DriveError> {
        // A share link writes nothing yet (Drive's "not built yet" 2).
        if self.share.is_some() {
            return Err(DriveError::Denied);
        }
        let hash = tree::hash_of(&bytes);
        let size = bytes.len() as u64;
        // The bytes first: the tree only ever names a blob Drive holds.
        net::fetch(
            "PUT",
            self.url(&format!("/blobs/{hash}")),
            Some((bytes, "application/octet-stream")),
            None,
            self.token().await?,
            path.0.clone(),
        )
        .await?;
        if self.live().await?.put(org, path, size, &hash, base).await? == live::Answer::Unsaid {
            self.on_drive(org, path, &hash).await?;
        }
        Ok(hash)
    }

    async fn comments(&self, link: &ShareLink, path: &DocPath) -> Result<Vec<Comment>, DriveError> {
        let part = self.shared_part(link, path);
        let route = format!(
            "/s/{}/{}/comments?part={}&path={}",
            encode(&link.org.0),
            encode(&link.token),
            encode(&part),
            encode(path.as_str())
        );
        Ok(parsed::<Threads>(&self.get(&route, None, path.as_str()).await?)?.into())
    }

    async fn comment(&self, link: &ShareLink, path: &DocPath, name: &str, body: &str, at_ms: Option<i64>) -> Result<String, DriveError> {
        let part = self.shared_part(link, path);
        let route = format!("/s/{}/{}/comments", encode(&link.org.0), encode(&link.token));
        let note = serde_json::json!({ "part": part, "path": path.as_str(), "name": name, "body": body, "at_ms": at_ms }).to_string();
        Ok(parsed::<Said>(&self.send_json("POST", &route, note, path.as_str()).await?)?.id)
    }

    async fn projects(&self, org: &OrgId) -> Result<Vec<ProjectInfo>, DriveError> {
        self.in_registry(org, |doc| Ok(space::list(doc))).await
    }

    async fn create_project(&self, org: &OrgId, name: &str, kind: &str, parts: &[DocPath]) -> Result<ProjectInfo, DriveError> {
        self.in_registry(org, |doc| space::create(doc, name, kind, parts)).await
    }

    async fn set_parts(&self, org: &OrgId, project: &str, parts: &[DocPath]) -> Result<(), DriveError> {
        self.in_registry(org, |doc| space::set_parts(doc, project, parts)).await
    }

    async fn link_doc(&self, org: &OrgId, project: &str, doc: &str, on: bool) -> Result<(), DriveError> {
        self.in_registry(org, |registry| space::link_doc(registry, project, doc, on)).await
    }

    async fn create_share(&self, org: &OrgId, request: &ShareRequest) -> Result<ShareLink, DriveError> {
        let token = space::uuid_v4(random_bytes()?);
        self.in_registry(org, |doc| space::create_share(doc, org, &token, request)).await
    }

    async fn shares(&self, org: &OrgId, project: &str) -> Result<Vec<ShareInfo>, DriveError> {
        self.in_registry(org, |doc| space::shares(doc, org, project)).await
    }

    async fn remove_share(&self, org: &OrgId, token: &str) -> Result<(), DriveError> {
        self.in_registry(org, |doc| space::remove_share(doc, token)).await
    }
}

/// 16 bytes from the OS's random source (the browser's `crypto.getRandomValues`).
fn random_bytes() -> Result<[u8; 16], DriveError> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|why| DriveError::Unexpected {
        why: format!("no random source: {why}"),
    })?;
    Ok(bytes)
}

impl WebDrive {
    /// `work` done on `org`'s registry (`{org}/drive:space`) once the node's
    /// copy is here, and what it edited sent. Refused for a share link's
    /// page and when nobody is signed in: the registry is the org's.
    async fn in_registry<T>(&self, org: &OrgId, work: impl FnOnce(&loro::LoroDoc) -> Result<T, DriveError>) -> Result<T, DriveError> {
        if self.share.is_some() {
            return Err(DriveError::Denied);
        }
        if self.token().await?.is_none() {
            return Err(DriveError::SignedOut);
        }
        let (live, doc_id) = (self.live().await?, space::space_doc(org));
        let doc = live.synced_doc(&doc_id).await?;
        let done = work(&doc)?;
        live.commit(&doc_id);
        // A link handed out before Drive has it opens nothing.
        match live.saved(&doc_id).await? {
            live::Answer::Saved => Ok(done),
            live::Answer::Unsaid => Err(DriveError::Unreachable {
                why: "there is no room left here, so whether Drive has it isn't known: look before trying again".into(),
            }),
        }
    }

    /// `folder` listed again every [`POLL_MS`], what changed told.
    fn poll(&self, org: &OrgId, folder: &DocPath, mut changed: OnChange) -> Subscription {
        let (drive, org, folder) = (self.clone(), org.clone(), folder.clone());
        let told_org = org.clone();
        let mut last: Option<Listing> = None;
        net::every(
            POLL_MS,
            move || {
                let (drive, org, folder) = (drive.clone(), org.clone(), folder.clone());
                async move { drive.list(&org, Some(&folder)).await.ok() }
            },
            move |listing: Option<Listing>| {
                let Some(listing) = listing else { return };
                if let Some(before) = &last {
                    for change in changes(&told_org, before, &listing) {
                        changed(change);
                    }
                }
                last = Some(listing);
            },
        )
    }

    /// What `link` opens, its files' parts kept when it's this page's link.
    async fn open_share_here(&self, link: &ShareLink) -> Result<Shared, DriveError> {
        let route = format!("/s/{}/{}/grant", encode(&link.org.0), encode(&link.token));
        let grant = parsed::<Grant>(&self.get(&route, None, "share link").await?)?;
        self.meets.set(Some(grant.meets));
        let shared: Shared = grant.into();
        if let Some((mine, parts)) = &self.share
            && mine == link
        {
            *parts.borrow_mut() = shared.files.iter().map(|file| (file.path.clone(), file.part.clone())).collect();
        }
        Ok(shared)
    }
}

/// `GET /s/{space}/{token}/comments`, as Drive answers it.
#[derive(Deserialize)]
struct Threads {
    #[serde(default)]
    threads: Vec<Thread>,
}

#[derive(Deserialize)]
struct Thread {
    id: String,
    #[serde(default)]
    by: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    created: i64,
    #[serde(default)]
    resolved: bool,
    #[serde(default)]
    at: Option<i64>,
}

impl From<Threads> for Vec<Comment> {
    fn from(threads: Threads) -> Vec<Comment> {
        threads
            .threads
            .into_iter()
            .map(|thread| Comment {
                id: thread.id,
                by: thread.by,
                body: thread.body,
                at_ms: thread.at,
                created: thread.created,
                resolved: thread.resolved,
            })
            .collect()
    }
}

/// `POST /s/{space}/{token}/comments`'s answer.
#[derive(Deserialize)]
struct Said {
    id: String,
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
        // An error's message alone: printed whole it is a stack trace, on someone's phone.
        let said = why
            .as_string()
            .or_else(|| why.dyn_ref::<js_sys::Error>().map(|error| String::from(error.message())));
        DriveError::Unreachable {
            why: said.unwrap_or_else(|| format!("{why:?}")),
        }
    }

    /// How long Drive has to start answering a read, to take an upload, and to
    /// finish sending what it answered, ms. A request never waits for ever: a page
    /// that does is a splash that says "Opening…" with no way to know why.
    const ANSWER_MS: i32 = 30_000;
    const UPLOAD_MS: i32 = 300_000;
    const BODY_MS: i32 = 180_000;

    /// A timer that aborts a request when it runs out, and is cleared when dropped.
    struct Deadline {
        window: web_sys::Window,
        id: i32,
        _fire: wasm_bindgen::closure::Closure<dyn FnMut()>,
    }

    impl Deadline {
        fn start(window: &web_sys::Window, controller: &web_sys::AbortController, fired: &Rc<Cell<i32>>, ms: i32) -> Deadline {
            let (controller, fired) = (controller.clone(), fired.clone());
            let fire = wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || {
                fired.set(ms);
                controller.abort();
            });
            let id = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(fire.as_ref().unchecked_ref(), ms)
                .unwrap_or(0);
            Deadline {
                window: window.clone(),
                id,
                _fire: fire,
            }
        }
    }

    impl Drop for Deadline {
        fn drop(&mut self) {
            self.window.clear_timeout_with_handle(self.id);
        }
    }

    /// `method` `url` (a `range` of it, a JSON `body`), its body's bytes, or the refusal.
    pub async fn fetch(
        method: &str,
        url: String,
        body: Option<(Vec<u8>, &'static str)>,
        range: Option<ByteRange>,
        bearer: Option<String>,
        what: String,
    ) -> Result<Vec<u8>, DriveError> {
        let init = web_sys::RequestInit::new();
        init.set_method(method);
        init.set_credentials(web_sys::RequestCredentials::SameOrigin);
        // Never from the browser's cache: a file's address (`/tree/file?path=`) stays while what is
        // there changes (another device's edit), and a stale answer is an edit never shown.
        init.set_cache(web_sys::RequestCache::NoStore);
        let controller = web_sys::AbortController::new().map_err(unreachable)?;
        init.set_signal(Some(&controller.signal()));
        let first = if body.is_some() { UPLOAD_MS } else { ANSWER_MS };
        if let Some((bytes, _)) = &body {
            init.set_body(&js_sys::Uint8Array::from(bytes.as_slice()).into());
        }
        let request = web_sys::Request::new_with_str_and_init(&url, &init).map_err(unreachable)?;
        let headers = request.headers();
        if let Some(range) = range {
            headers
                .set("Range", &format!("bytes={}-{}", range.start, range.end - 1))
                .map_err(unreachable)?;
        }
        if let Some((_, kind)) = &body {
            headers.set("Content-Type", kind).map_err(unreachable)?;
        }
        if let Some(token) = bearer {
            headers.set("Authorization", &format!("Bearer {token}")).map_err(unreachable)?;
        }
        let window = web_sys::window().ok_or_else(|| DriveError::Unreachable { why: "no window".into() })?;
        // The ms of the deadline that ran out (0: none did), to say what was waited for.
        let fired = Rc::new(Cell::new(0));
        let timed_out = |why: wasm_bindgen::JsValue| match fired.get() {
            0 => unreachable(why),
            ms => DriveError::Unreachable {
                why: format!("Drive gave no answer to {what} in {} s", ms / 1000),
            },
        };
        let waiting = Deadline::start(&window, &controller, &fired, first);
        let response: web_sys::Response = JsFuture::from(window.fetch_with_request(&request))
            .await
            .map_err(&timed_out)?
            .dyn_into()
            .map_err(unreachable)?;
        drop(waiting);
        let status = response.status();
        // Asked past the end: nothing there.
        if status == 416 {
            return Ok(Vec::new());
        }
        if !(200..=299).contains(&status) {
            return Err(super::refused(status, &what));
        }
        let sending = Deadline::start(&window, &controller, &fired, BODY_MS);
        let body = JsFuture::from(response.array_buffer().map_err(unreachable)?)
            .await
            .map_err(&timed_out)?;
        drop(sending);
        Ok(js_sys::Uint8Array::new(&body).to_vec())
    }

    /// A page is ready from the start.
    pub fn started() -> bool {
        true
    }

    pub fn origin() -> String {
        web_sys::window()
            .and_then(|window| window.location().origin().ok())
            .unwrap_or_default()
    }

    /// Now, ms since the epoch.
    pub fn now_ms() -> f64 {
        js_sys::Date::now()
    }

    /// `work` on the page's own executor.
    pub fn spawn(work: impl Future<Output = ()> + 'static) {
        wasm_bindgen_futures::spawn_local(work);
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
    pub fn every<T: 'static, F: Future<Output = T> + 'static>(
        ms: u32,
        ask: impl Fn() -> F + 'static,
        mut told: impl FnMut(T) + 'static,
    ) -> Subscription {
        let stopped = Rc::new(Cell::new(false));
        let running = stopped.clone();
        spawn(async move {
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
use native as net;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_are_drives_and_encode_their_values() {
        let drive = WebDrive::new("/studio/api/", None);
        let path = DocPath::new("Studio/Songs/Paper Boats/Paper Boats.session").unwrap();
        assert_eq!(
            drive.file_route(&OrgId("cbu".into()), &path),
            "/tree/file?space=cbu&path=Studio%2FSongs%2FPaper%20Boats%2FPaper%20Boats.session"
        );
        assert_eq!(drive.url("/orgs"), "/studio/api/orgs");
        let link = ShareLink {
            org: OrgId("cbu".into()),
            token: "t k".into(),
        };
        let shared = WebDrive::new("/api", Some(link));
        assert_eq!(
            shared.file_route(&OrgId("cbu".into()), &path),
            "/s/cbu/t%20k/file?part=&path=Studio%2FSongs%2FPaper%20Boats%2FPaper%20Boats.session"
        );
    }

    #[test]
    fn drives_answers_read_as_the_contracts() {
        let session: Session = serde_json::from_str::<Orgs>(
            r#"{"signed_in":true,"who":"ava","auth":{"issuer":"https://auth.x","client_id":"drive"},"default":"cbu","orgs":["cbu","fts"]}"#,
        )
        .unwrap()
        .into();
        assert_eq!((session.orgs.len(), session.default), (2, Some(OrgId("cbu".into()))));
        assert_eq!(session.sign_in.unwrap().client_id, "drive");
        let out: Session = serde_json::from_str::<Orgs>(r#"{"signed_in":false,"auth":null,"orgs":[],"default":""}"#)
            .unwrap()
            .into();
        assert_eq!((out.signed_in, out.default, out.sign_in), (false, None, None));
        let listing: Listing = serde_json::from_str::<Tree>(
            r#"{"path":"Studio","place":"tree","entries":[{"source":"tree","name":"Songs","dir":true,"logical":"Studio/Songs"},{"source":"tree","name":"a.setlist","dir":false,"size":3,"mtime":1,"hash":"","id":"1@2","logical":"Studio/a.setlist"}]}"#,
        )
        .unwrap()
        .into();
        assert!(listing.entries[0].dir);
        assert_eq!((listing.entries[1].size, &listing.entries[1].hash), (3, &None));
        let shared: Shared = serde_json::from_str::<Grant>(
            r#"{"space":"cbu","project":{"id":"p","name":"Recital"},"level":"comment","person":"","kinds":[],"download":true,"comments":true,"expires":null,"files":[{"part":"set","label":"Set","path":"Setlists/R.setlist","name":"R.setlist","size":9,"mtime":0}]}"#,
        )
        .unwrap()
        .into();
        assert_eq!(
            (shared.level, shared.person, shared.files[0].part.as_str()),
            (Level::Comment, None, "set")
        );
    }

    #[test]
    fn a_polled_folder_tells_what_changed_and_what_went() {
        let org = OrgId("o".into());
        let entry = |path: &str, hash: &str| Entry {
            path: DocPath::new(path).unwrap(),
            dir: false,
            size: 1,
            hash: Some(hash.into()),
        };
        let before = Listing {
            entries: vec![entry("S/a", "1"), entry("S/b", "1")],
        };
        let after = Listing {
            entries: vec![entry("S/a", "2"), entry("S/c", "1")],
        };
        let told: Vec<(String, bool)> = changes(&org, &before, &after)
            .into_iter()
            .map(|change| (change.path.0, change.gone))
            .collect();
        assert_eq!(told, vec![("S/a".into(), false), ("S/c".into(), false), ("S/b".into(), true)]);
    }

    #[test]
    fn a_share_lists_its_files_by_folder() {
        let files: BTreeMap<DocPath, String> = [("Setlists/R.setlist", "set"), ("Songs/A/A.song", "set")]
            .into_iter()
            .map(|(path, part)| (DocPath::new(path).unwrap(), part.to_owned()))
            .collect();
        let top = shared_listing(&files, &BTreeMap::new(), None);
        assert!(top.entries.iter().all(|entry| entry.dir));
        let songs = shared_listing(&files, &BTreeMap::new(), DocPath::new("Songs").as_ref());
        assert_eq!(songs.entries[0].path.as_str(), "Songs/A");
    }

    #[test]
    fn sync_is_beside_the_api_on_the_pages_origin() {
        assert_eq!(
            sync_url("/studio/api", "https://next.fasttrackstudio.app"),
            "wss://next.fasttrackstudio.app/studio/api/sync"
        );
        assert_eq!(
            sync_url("http://127.0.0.1:8096", "http://localhost:8080"),
            "ws://127.0.0.1:8096/sync"
        );
    }

    #[test]
    fn drives_comments_read_as_the_contracts() {
        let said: Vec<Comment> = serde_json::from_str::<Threads>(r#"{"threads":[{"id":"c1","by":"Ava (guest)","created":5,"body":"Louder","resolved":false,"version":"v","at":42000,"replies":[]}],"version":"v"}"#).unwrap().into();
        assert_eq!((said[0].at_ms, said[0].by.as_str()), (Some(42000), "Ava (guest)"));
    }

    #[test]
    fn natively_every_call_says_drive_cant_be_reached() {
        let drive = WebDrive::new("/api", None);
        assert!(matches!(pollster::block_on(drive.session()), Err(DriveError::Unreachable { .. })));
    }

    #[test]
    fn a_grants_expiry_in_ms_reads_as_seconds() {
        let grant = r#"{"space":"cbu","project":{"id":"p","name":"R"},"level":"view","expires":1900000000000,"files":[]}"#;
        let shared: Shared = serde_json::from_str::<Grant>(grant).unwrap().into();
        assert_eq!(shared.expires, Some(1_900_000_000));
    }

    #[test]
    fn projects_and_links_are_refused_to_a_share_links_page_and_to_nobody() {
        let org = OrgId("cbu".into());
        let link = ShareLink {
            org: org.clone(),
            token: "t".into(),
        };
        for drive in [WebDrive::new("/api", Some(link)), WebDrive::anonymous("/api")] {
            assert!(matches!(
                pollster::block_on(drive.projects(&org)),
                Err(DriveError::Denied | DriveError::SignedOut)
            ));
            assert!(matches!(
                pollster::block_on(drive.remove_share(&org, "t")),
                Err(DriveError::Denied | DriveError::SignedOut)
            ));
        }
    }
}
