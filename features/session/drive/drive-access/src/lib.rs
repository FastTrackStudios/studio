//! What Studio reads from Drive where it can't see Drive's files on a disk
//! (a browser): an organization's Studio folder listed and read, media read
//! by byte range, told when something changes, and a share link opened.
//! Drive owns the storage (documents, the object store behind media, who
//! may read what); Studio only asks. The wire form, for the server Drive
//! runs, is `docs/web.md`.
//!
//! - [`DriveAccess`]: the service. `web-drive-access` speaks it over HTTP
//!   and a WebSocket; `drive-access-fake` keeps it in memory (the harness,
//!   tests).
//! - Paths ([`DocPath`]) are inside an organization's Studio folder, the
//!   same two folders Studio reads on a computer: `Songs/…` and
//!   `Setlists/…` (`setlist-files`' layout), `/`-separated, never `..`.
//! - A share link ([`ShareToken`]) opens one setlist (and what it
//!   references) at a [`Level`]: the token goes with every request instead
//!   of a sign-in.
//!
//! **What every implementation promises** (`drive-access-conformance`):
//! the listing holds every file with its size; a file reads back as
//! listed; a range is exactly those bytes (clipped at the end, empty past
//! it); a path outside the folder or not there is refused, never guessed;
//! a change is told to whoever is subscribed, and not after they stop; a
//! share link opens its own setlist only, and an unknown token is refused.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

/// An organization's id, as Drive names it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OrgId(pub String);

/// An organization this person (or this share link) can open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Org {
    pub id: OrgId,
    pub name: String,
}

/// A file's path inside an organization's Studio folder: `Songs/…` or
/// `Setlists/…`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DocPath(pub String);

impl DocPath {
    /// `path`, if it's a path inside the folder: relative, `/`-separated,
    /// no empty, `.` or `..` part.
    pub fn new(path: &str) -> Option<DocPath> {
        let fine = !path.is_empty() && path.split('/').all(|part| !part.is_empty() && part != "." && part != "..");
        fine.then(|| DocPath(path.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A file in the listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub path: DocPath,
    /// Bytes.
    pub size: u64,
    /// Drive's revision of it: a different one, different contents.
    pub revision: u64,
}

/// An organization's Studio folder, listed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Listing {
    pub entries: Vec<Entry>,
}

/// Bytes `start..end` of a file (`end` exclusive).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByteRange {
    pub start: u64,
    pub end: u64,
}

/// A file changed (written, or `gone`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub org: OrgId,
    pub path: DocPath,
    pub revision: u64,
    #[serde(default)]
    pub gone: bool,
}

/// What a share link lets its holder do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    View,
    Comment,
    Edit,
}

/// A share link's token: the last part of its URL.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ShareToken(pub String);

/// What a share link opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shared {
    pub org: Org,
    /// The setlist's file.
    pub setlist: DocPath,
    pub level: Level,
    /// When it stops working, seconds since 1970; none: until revoked.
    #[serde(default)]
    pub expires: Option<u64>,
}

/// Why Drive said no.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum DriveError {
    #[error("{path} isn't there")]
    NotFound { path: String },
    #[error("not allowed: sign in, or ask for a link that opens it")]
    Denied,
    #[error("this link has expired")]
    Expired,
    #[error("Drive can't be reached: {why}")]
    Unreachable { why: String },
    #[error("Drive answered something unexpected: {why}")]
    Unexpected { why: String },
}

/// Told each change, until its [`Subscription`] is dropped.
pub type OnChange = Box<dyn FnMut(Change)>;

/// A subscription: dropped, nothing more is told.
pub struct Subscription(Option<Box<dyn FnOnce()>>);

impl Subscription {
    /// `stop` runs when it's dropped.
    pub fn new(stop: impl FnOnce() + 'static) -> Subscription {
        Subscription(Some(Box::new(stop)))
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(stop) = self.0.take() {
            stop();
        }
    }
}

impl core::fmt::Debug for Subscription {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Subscription")
    }
}

/// Studio's files on Drive, from somewhere that can't see them on a disk.
/// Single-threaded (a browser's): futures needn't be `Send`.
#[allow(async_fn_in_trait, reason = "used generically, on one thread")]
pub trait DriveAccess {
    /// The organizations this person (or link) can open.
    async fn orgs(&self) -> Result<Vec<Org>, DriveError>;

    /// Everything in `org`'s Studio folder.
    async fn list(&self, org: &OrgId) -> Result<Listing, DriveError>;

    /// A file's bytes, whole (a document: a setlist, a song, a session).
    async fn read(&self, org: &OrgId, path: &DocPath) -> Result<Vec<u8>, DriveError>;

    /// Part of a file (media: audio, a venue's model), clipped at its end.
    async fn range(&self, org: &OrgId, path: &DocPath, range: ByteRange) -> Result<Vec<u8>, DriveError>;

    /// `changed` is told each change in `org` until the subscription is
    /// dropped.
    fn subscribe(&self, org: &OrgId, changed: OnChange) -> Subscription;

    /// What share link `token` opens.
    async fn open_share(&self, token: &ShareToken) -> Result<Shared, DriveError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_inside_the_folder_or_refused() {
        assert_eq!(DocPath::new("Setlists/Recital.setlist").unwrap().as_str(), "Setlists/Recital.setlist");
        for bad in ["", "/Songs/a", "Songs//a", "Songs/../../etc", "./Songs", "Songs/"] {
            assert_eq!(DocPath::new(bad), None, "{bad}");
        }
    }

    #[test]
    fn dropping_a_subscription_stops_it_once() {
        let stopped = alloc::rc::Rc::new(core::cell::Cell::new(0));
        let counted = stopped.clone();
        drop(Subscription::new(move || counted.set(counted.get() + 1)));
        assert_eq!(stopped.get(), 1);
    }

    #[test]
    fn errors_and_levels_have_their_wire_names() {
        assert_eq!(serde_json::to_string(&DriveError::Denied).unwrap(), r#"{"error":"denied"}"#);
        assert_eq!(serde_json::to_string(&Level::View).unwrap(), r#""view""#);
        let shared: Shared = serde_json::from_str(r#"{"org":{"id":"cbu","name":"CBU"},"setlist":"Setlists/Recital.setlist","level":"view"}"#).unwrap();
        assert_eq!(shared.expires, None);
    }
}
