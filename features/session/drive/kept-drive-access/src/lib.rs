//! [`Kept`]: a [`DriveAccess`] over another that keeps, on this device, who
//! was signed in and every folder and file read through it, and answers from
//! those when Drive can't be reached: a page opens where there is no network
//! with what it last had.
//!
//! - Drive is always asked first. What is kept is given only for
//!   [`DriveError::Unreachable`], or when Drive has said nothing for the
//!   device's patience ([`Device::patience`]: a network that is there and
//!   carries nothing); a refusal is a refusal.
//! - A file is kept with the version it was read at, and a kept folder says
//!   that version of it, never a newer one: an edit made with no network is
//!   then written over what was really read, and someone else's change made
//!   meanwhile is met as one (a conflict, merged), not written over.
//! - Writes go to Drive or fail. What's written is kept.
//! - Another person signing in here, or nobody ([`Device::left`]), and all of
//!   it goes.

pub mod browser;
pub mod memory;

use std::cell::{Cell, RefCell};
use std::pin::pin;
use std::rc::Rc;

use drive_access::{
    ByteRange, Comment, DocPath, DriveAccess, DriveError, Entry, Listing, OnChange, OrgId, ProjectInfo, Session, ShareInfo, ShareLink,
    ShareRequest, Shared, SignedUrl, Subscription,
};
use futures_util::future::{Either, select};

/// Where things are kept, by key. A device that can't keep something doesn't:
/// it is then not there the next time.
#[allow(async_fn_in_trait, reason = "used generically, on one thread")]
pub trait Device {
    async fn get(&self, key: &str) -> Option<Vec<u8>>;
    /// Whether it is kept.
    async fn put(&self, key: &str, bytes: Vec<u8>) -> bool;
    async fn remove(&self, key: &str);
    /// Everything kept goes.
    async fn clear(&self);
    /// Returns when Drive has been waited for long enough, given that what it
    /// was asked is kept here.
    async fn patience(&self);
    /// Which sign-in is here, also while it can't be renewed; none once
    /// whoever it was has signed out.
    fn signed_in(&self) -> Option<String>;
    /// `key` this page's own, until the claim is dropped or the page closed;
    /// none while another page has it.
    async fn claim(&self, key: &str) -> Option<Claim>;
}

/// A key only one page has at a time ([`Device::claim`]).
pub struct Claim(Option<Box<dyn FnOnce()>>);

impl Claim {
    pub fn new(let_go: impl FnOnce() + 'static) -> Claim {
        Claim(Some(Box::new(let_go)))
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Some(let_go) = self.0.take() {
            let_go();
        }
    }
}

/// Drive `D`, what's read of it kept on `S`. Clones share both.
#[derive(Debug, Clone)]
pub struct Kept<D, S> {
    drive: D,
    device: S,
    away: Rc<Cell<bool>>,
    /// The sign-in this page is open for: what's kept is shown to it alone.
    page: Rc<RefCell<Option<String>>>,
}

const SESSION: &str = "session";
/// The sign-in what's kept is of.
const SIGN_IN: &str = "sign-in";

fn folder_key(org: &OrgId, folder: Option<&DocPath>) -> String {
    format!("folder/{}/{}", org.0, folder.map_or("", DocPath::as_str))
}

fn file_key(org: &OrgId, path: &DocPath) -> String {
    format!("file/{}/{}", org.0, path.as_str())
}

/// The key of the version a file is kept at.
fn version_key(org: &OrgId, path: &DocPath) -> String {
    format!("version/{}/{}", org.0, path.as_str())
}

impl<D: DriveAccess, S: Device> Kept<D, S> {
    pub fn new(drive: D, device: S) -> Kept<D, S> {
        Kept {
            drive,
            device,
            away: Rc::default(),
            page: Rc::default(),
        }
    }

    /// Whether what's kept here is for this page: whoever is signed in now is
    /// who it was kept for, and who the page was opened for.
    async fn ours(&self) -> bool {
        let Some(now) = self.device.signed_in() else { return false };
        if let Some(page) = &*self.page.borrow() {
            return *page == now;
        }
        // A sign-in kept before they were told apart has no name.
        let of = self.device.get(SIGN_IN).await.unwrap_or_default();
        let ours = of == now.as_bytes();
        if ours {
            *self.page.borrow_mut() = Some(now);
        }
        ours
    }

    async fn kept_for_us(&self, key: &str) -> Option<Vec<u8>> {
        if self.ours().await { self.device.get(key).await } else { None }
    }

    /// Whether the last answer was one kept here, Drive not having been reached.
    #[must_use]
    pub fn away(&self) -> bool {
        self.away.get()
    }

    /// The file at `path`, `hash` on Drive now, kept here at that version:
    /// read when it isn't yet. Whether it is.
    pub async fn keep(&self, org: &OrgId, path: &DocPath, hash: &str) -> bool {
        if self.version(org, path).await.as_deref() == Some(hash) {
            return true;
        }
        match self.drive.read(org, path).await {
            Ok(bytes) => {
                self.keep_file(org, path, bytes).await;
                true
            }
            Err(_) => false,
        }
    }

    /// What Drive answers (`ask`), unless it can't be reached, takes too long
    /// or can't renew the sign-in just now, and `key` is kept: then that (`Err`).
    async fn answer<T>(&self, key: &str, ask: impl Future<Output = Result<T, DriveError>>) -> Result<T, Instead> {
        let mut ask = pin!(ask);
        let asked = match select(ask.as_mut(), pin!(self.device.patience())).await {
            Either::Left((asked, _)) => asked,
            Either::Right(((), _)) => match self.kept_for_us(key).await {
                Some(bytes) => {
                    self.away.set(true);
                    return Err(Instead::Kept(bytes));
                }
                None => ask.await,
            },
        };
        match asked {
            Ok(answer) => {
                self.away.set(false);
                *self.page.borrow_mut() = self.device.signed_in();
                Ok(answer)
            }
            Err(why @ (DriveError::Unreachable { .. } | DriveError::SignedOut)) => match self.kept_for_us(key).await {
                Some(bytes) => {
                    self.away.set(true);
                    Err(Instead::Kept(bytes))
                }
                None => Err(Instead::Refused(why)),
            },
            Err(why) => Err(Instead::Refused(why)),
        }
    }

    async fn kept<T: serde::de::DeserializeOwned>(&self, key: &str) -> Option<T> {
        serde_json::from_slice(&self.device.get(key).await?).ok()
    }

    async fn put<T: serde::Serialize>(&self, key: &str, what: &T) {
        if let Ok(json) = serde_json::to_vec(what) {
            self.device.put(key, json).await;
        }
    }

    async fn version(&self, org: &OrgId, path: &DocPath) -> Option<String> {
        String::from_utf8(self.device.get(&version_key(org, path)).await?).ok()
    }

    /// `bytes` kept as `path`, at the version they are.
    async fn keep_file(&self, org: &OrgId, path: &DocPath, bytes: Vec<u8>) {
        let hash = self.drive.hash_of(&bytes);
        // The version last, and gone while the bytes change: a page closed
        // half way leaves bytes no folder names, never bytes under another's version.
        self.device.remove(&version_key(org, path)).await;
        if self.device.put(&file_key(org, path), bytes).await {
            self.device.put(&version_key(org, path), hash.into_bytes()).await;
        }
    }

    async fn forget_file(&self, org: &OrgId, path: &DocPath) {
        self.device.remove(&version_key(org, path)).await;
        self.device.remove(&file_key(org, path)).await;
    }

    /// `path`, just written, named in its folder as kept here, so it is
    /// listed with no network too. The folders made for it are kept as well;
    /// one that was there and never listed isn't, for what else is in it
    /// isn't known.
    async fn name_in_folder(&self, org: &OrgId, path: &DocPath, size: u64, hash: &str) {
        let mut child = Entry {
            path: path.clone(),
            dir: false,
            size,
            hash: Some(hash.to_owned()),
        };
        let mut made = Vec::new();
        loop {
            let folder = child.path.as_str().rsplit_once('/').and_then(|(folder, _)| DocPath::new(folder));
            let key = folder_key(org, folder.as_ref());
            if let Some(mut listing) = self.kept::<Listing>(&key).await {
                match listing.entries.iter_mut().find(|entry| entry.path == child.path) {
                    Some(_) if child.dir => return,
                    Some(entry) => *entry = child,
                    None => listing.entries.push(child),
                }
                made.push((key, listing));
                break;
            }
            made.push((key, Listing { entries: vec![child] }));
            let Some(path) = folder else { return };
            child = Entry {
                path,
                dir: true,
                size: 0,
                hash: None,
            };
        }
        for (key, listing) in &made {
            self.put(key, listing).await;
        }
    }
}

/// Not Drive's answer.
enum Instead {
    /// What's kept of it.
    Kept(Vec<u8>),
    Refused(DriveError),
}

/// What's kept read as `T`.
fn read_back<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, DriveError> {
    serde_json::from_slice(bytes).map_err(|why| DriveError::Unreachable {
        why: format!("and what this device kept doesn't read: {why}"),
    })
}

impl<D: DriveAccess, S: Device> DriveAccess for Kept<D, S> {
    async fn session(&self) -> Result<Session, DriveError> {
        match self.answer(SESSION, self.drive.session()).await {
            Ok(session) if session.signed_in => {
                let before: Option<Session> = self.kept(SESSION).await;
                if before.is_some_and(|before| before.who != session.who) {
                    self.device.clear().await;
                }
                self.put(SESSION, &session).await;
                if let Some(now) = self.device.signed_in() {
                    self.device.put(SIGN_IN, now.into_bytes()).await;
                }
                Ok(session)
            }
            Ok(session) => {
                if self.device.signed_in().is_none() {
                    self.device.clear().await;
                }
                Ok(session)
            }
            Err(Instead::Kept(bytes)) => read_back(&bytes),
            Err(Instead::Refused(why)) => {
                // Signed out since: nobody's to open here any more, network or not.
                let someones = self.device.get(SESSION).await.is_some();
                if self.device.signed_in().is_none() && someones {
                    self.device.clear().await;
                    return Err(DriveError::SignedOut);
                }
                Err(why)
            }
        }
    }

    async fn list(&self, org: &OrgId, folder: Option<&DocPath>) -> Result<Listing, DriveError> {
        let key = folder_key(org, folder);
        match self.answer(&key, self.drive.list(org, folder)).await {
            Ok(listing) => {
                // What's gone from the folder is gone from here.
                let before: Listing = self.kept(&key).await.unwrap_or_default();
                for gone in before
                    .entries
                    .iter()
                    .filter(|old| !old.dir && !listing.entries.iter().any(|entry| entry.path == old.path))
                {
                    self.forget_file(org, &gone.path).await;
                }
                if before != listing {
                    self.put(&key, &listing).await;
                }
                Ok(listing)
            }
            Err(Instead::Kept(bytes)) => {
                let mut listing: Listing = read_back(&bytes)?;
                for entry in listing.entries.iter_mut().filter(|entry| !entry.dir) {
                    if let Some(version) = self.version(org, &entry.path).await {
                        entry.hash = Some(version);
                    }
                }
                Ok(listing)
            }
            Err(Instead::Refused(why)) => {
                if matches!(why, DriveError::NotFound { .. }) {
                    let before: Listing = self.kept(&key).await.unwrap_or_default();
                    for gone in before.entries.iter().filter(|old| !old.dir) {
                        self.forget_file(org, &gone.path).await;
                    }
                    // Kept as empty: what's written there later is named in it.
                    self.put(&key, &Listing::default()).await;
                }
                Err(why)
            }
        }
    }

    async fn read(&self, org: &OrgId, path: &DocPath) -> Result<Vec<u8>, DriveError> {
        let version = version_key(org, path);
        match self.answer(&version, self.drive.read(org, path)).await {
            Ok(bytes) => {
                self.keep_file(org, path, bytes.clone()).await;
                Ok(bytes)
            }
            Err(Instead::Kept(_)) => {
                let missing = || DriveError::Unreachable {
                    why: "and this device hasn't kept it".to_owned(),
                };
                self.device.get(&file_key(org, path)).await.ok_or_else(missing)
            }
            Err(Instead::Refused(why)) => {
                if matches!(why, DriveError::NotFound { .. }) {
                    self.forget_file(org, path).await;
                }
                Err(why)
            }
        }
    }

    async fn write(&self, org: &OrgId, path: &DocPath, bytes: Vec<u8>, base: Option<&str>) -> Result<String, DriveError> {
        let hash = self.drive.write(org, path, bytes.clone(), base).await?;
        self.away.set(false);
        let size = bytes.len() as u64;
        self.keep_file(org, path, bytes).await;
        self.name_in_folder(org, path, size, &hash).await;
        Ok(hash)
    }

    fn hash_of(&self, bytes: &[u8]) -> String {
        self.drive.hash_of(bytes)
    }

    async fn range(&self, org: &OrgId, path: &DocPath, range: ByteRange) -> Result<Vec<u8>, DriveError> {
        self.drive.range(org, path, range).await
    }

    async fn media_url(&self, org: &OrgId, hash: &str) -> Result<SignedUrl, DriveError> {
        self.drive.media_url(org, hash).await
    }

    fn subscribe(&self, org: &OrgId, folder: &DocPath, changed: OnChange) -> Subscription {
        self.drive.subscribe(org, folder, changed)
    }

    async fn open_share(&self, link: &ShareLink) -> Result<Shared, DriveError> {
        self.drive.open_share(link).await
    }

    async fn comments(&self, link: &ShareLink, path: &DocPath) -> Result<Vec<Comment>, DriveError> {
        self.drive.comments(link, path).await
    }

    async fn comment(&self, link: &ShareLink, path: &DocPath, name: &str, body: &str, at_ms: Option<i64>) -> Result<String, DriveError> {
        self.drive.comment(link, path, name, body, at_ms).await
    }

    async fn projects(&self, org: &OrgId) -> Result<Vec<ProjectInfo>, DriveError> {
        self.drive.projects(org).await
    }

    async fn create_project(&self, org: &OrgId, name: &str, kind: &str, parts: &[DocPath]) -> Result<ProjectInfo, DriveError> {
        self.drive.create_project(org, name, kind, parts).await
    }

    async fn set_parts(&self, org: &OrgId, project: &str, parts: &[DocPath]) -> Result<(), DriveError> {
        self.drive.set_parts(org, project, parts).await
    }

    async fn link_doc(&self, org: &OrgId, project: &str, doc: &str, on: bool) -> Result<(), DriveError> {
        self.drive.link_doc(org, project, doc, on).await
    }

    async fn create_share(&self, org: &OrgId, request: &ShareRequest) -> Result<ShareLink, DriveError> {
        self.drive.create_share(org, request).await
    }

    async fn shares(&self, org: &OrgId, project: &str) -> Result<Vec<ShareInfo>, DriveError> {
        self.drive.shares(org, project).await
    }

    async fn remove_share(&self, org: &OrgId, token: &str) -> Result<(), DriveError> {
        self.drive.remove_share(org, token).await
    }
}

#[cfg(test)]
mod tests;
