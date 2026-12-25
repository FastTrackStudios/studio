//! What Studio reads from Drive where it can't see Drive's files on a disk
//! (a browser): who is signed in and their orgs, a folder of the org's
//! Drive tree listed, a file read (whole or a byte range), a signed URL for
//! media, told when a folder changes, a file written, a share link opened
//! and its comments read and added. Drive owns
//! the storage and who may read what; Studio only asks. The wire form is
//! Drive's (`docs/web.md` in the Drive repo); Studio's `docs/web.md` says
//! how the web app uses it.
//!
//! - [`DriveAccess`]: the service. `web-drive-access` speaks it over HTTP;
//!   `drive-access-fake` keeps it in memory (the harness, tests).
//! - Paths ([`DocPath`]) are logical paths in an org's Drive tree
//!   (`Studio/Setlists/Sunday.setlist`), `/`-separated, never `..`.
//! - A share link ([`ShareLink`]: the org and a token) opens a project's
//!   files at a [`Level`], for a person (their parts) or everyone.
//! - A project ([`ProjectInfo`]: a gig, a recording) is kept in the org's
//!   registry on Drive; its parts are folders of the org's tree (a
//!   setlist's folder, each song's), and it links app documents. Share
//!   links are made for it ([`ShareRequest`]) and listed ([`ShareInfo`]).
//!
//! **What every implementation promises** (`drive-access-conformance`): a
//! folder lists its files and folders with their sizes; a file reads back
//! as listed; a range is exactly those bytes (clipped at the end, empty
//! past it); a missing file or org is refused; a change under a subscribed
//! folder is told until the subscription is dropped; a share link opens
//! its own files and an unknown one is refused; a write reads back and is
//! told, and a write made over another version than the file's is refused
//! ([`DriveError::Conflict`]) and changes nothing; a project made is
//! listed with its parts and documents; a link made for it opens its
//! parts' files at its level, for its person, until it is removed; an
//! unknown project is refused ([`DriveError::NotFound`]).

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod device;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

/// An organization: Drive calls it a space.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OrgId(pub String);

/// Who this page is to Drive, and where to sign in.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Session {
    pub signed_in: bool,
    /// The account, when signed in.
    #[serde(default)]
    pub who: Option<String>,
    /// The orgs this account reads.
    #[serde(default)]
    pub orgs: Vec<OrgId>,
    /// The one to open when none is asked for.
    #[serde(default)]
    pub default: Option<OrgId>,
    /// The issuer to sign in with (none: this Drive has no sign-in).
    #[serde(default)]
    pub sign_in: Option<SignIn>,
}

/// An OIDC issuer and this app's client there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignIn {
    pub issuer: String,
    pub client_id: String,
}

/// A logical path in an org's Drive tree.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DocPath(pub String);

impl DocPath {
    /// `path` when it is inside the tree: relative, no empty, `.` or `..` part.
    pub fn new(path: &str) -> Option<DocPath> {
        let fine = !path.is_empty() && path.split('/').all(|part| !part.is_empty() && part != "." && part != "..");
        fine.then(|| DocPath(path.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `name` inside this folder.
    pub fn join(&self, name: &str) -> Option<DocPath> {
        DocPath::new(&alloc::format!("{}/{name}", self.0))
    }

    /// Whether this is `folder` or inside it.
    pub fn is_in(&self, folder: &DocPath) -> bool {
        self.0 == folder.0 || self.0.strip_prefix(folder.as_str()).is_some_and(|rest| rest.starts_with('/'))
    }
}

/// One thing in a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub path: DocPath,
    /// A folder (its size is 0).
    #[serde(default)]
    pub dir: bool,
    #[serde(default)]
    pub size: u64,
    /// The content's hash (BLAKE3 hex on Drive): changes when the file does.
    #[serde(default)]
    pub hash: Option<String>,
}

/// A folder's entries, one level.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Listing {
    pub entries: Vec<Entry>,
}

/// Bytes `start..end` of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByteRange {
    pub start: u64,
    pub end: u64,
}

/// A URL a browser streams media from with no token of its own (an
/// `<audio>`, a worker), good until `expires` (seconds since the epoch).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedUrl {
    pub url: String,
    pub expires: u64,
}

/// A file under a subscribed folder that changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub org: OrgId,
    pub path: DocPath,
    /// Its new hash (none: unknown, or gone).
    #[serde(default)]
    pub hash: Option<String>,
    /// It was removed.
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

/// A share link: `/s/{org}/{token}`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ShareLink {
    pub org: OrgId,
    pub token: String,
}

/// A project a link shares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
}

/// One of a link's files: its path in its part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedFile {
    pub part: String,
    #[serde(default)]
    pub label: String,
    pub path: DocPath,
    #[serde(default)]
    pub size: u64,
}

/// What a link opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shared {
    pub org: OrgId,
    pub project: Project,
    pub level: Level,
    /// The person the link is for (their parts); none: everyone's.
    #[serde(default)]
    pub person: Option<String>,
    /// Seconds since the epoch, after which the link is gone.
    #[serde(default)]
    pub expires: Option<u64>,
    pub files: Vec<SharedFile>,
}

/// A project of the org (a gig, a recording), as Drive keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub id: String,
    pub name: String,
    /// What it is, as a schema.org type: `MusicEvent`, `MusicRecording`,
    /// `Movie`, or plain `Project`.
    pub kind: String,
    /// When it was made, ms since the epoch.
    #[serde(default)]
    pub created: i64,
    /// Its parts that are folders of the org's tree (parts elsewhere, on a
    /// computer's own folders, are not listed here).
    #[serde(default)]
    pub parts: Vec<DocPath>,
    /// How many parts it has elsewhere: a link to it gives those too.
    #[serde(default)]
    pub elsewhere: usize,
    /// The app documents in it (`studio:setlist:sunday`).
    #[serde(default)]
    pub docs: Vec<String>,
}

/// A share link to make for a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareRequest {
    pub project: String,
    pub level: Level,
    /// The person it is for (their person key): an app shows their parts.
    /// None: everyone's.
    #[serde(default)]
    pub person: Option<String>,
    /// Only files of these kinds (`audio`); empty: every file.
    #[serde(default)]
    pub kinds: Vec<String>,
    /// Whether its files may be downloaded (else only played in the page).
    #[serde(default)]
    pub download: bool,
    /// Seconds since the epoch, after which the link is gone.
    #[serde(default)]
    pub expires: Option<u64>,
    /// Who made it, for the list of links.
    #[serde(default)]
    pub by: String,
}

/// A project's share link, as listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareInfo {
    pub link: ShareLink,
    pub project: String,
    pub level: Level,
    #[serde(default)]
    pub person: Option<String>,
    /// When it was made, ms since the epoch.
    #[serde(default)]
    pub created: i64,
    /// Seconds since the epoch, after which the link is gone.
    #[serde(default)]
    pub expires: Option<u64>,
    #[serde(default)]
    pub download: bool,
}

/// A note on a shared file, from someone holding the link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub id: String,
    /// Who wrote it, as Drive says it (`Ava (guest)`).
    pub by: String,
    pub body: String,
    /// When in the file it's about, ms (none: the whole file).
    #[serde(default)]
    pub at_ms: Option<i64>,
    /// When it was written, ms since the epoch.
    #[serde(default)]
    pub created: i64,
    #[serde(default)]
    pub resolved: bool,
}

/// Why Drive didn't give what was asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum DriveError {
    #[error("{path} isn't there")]
    NotFound { path: String },
    #[error("not allowed: sign in, or ask for a link that opens it")]
    Denied,
    /// Nobody is signed in on this page any more (the sign-in ran out, or
    /// somebody else signed in in another tab). Nothing is wrong with what
    /// was asked: it is good again once this person has signed in.
    #[error("you're not signed in: sign in to go on")]
    SignedOut,
    #[error("this link has expired")]
    Expired,
    #[error("Drive can't be reached: {why}")]
    Unreachable { why: String },
    #[error("Drive answered something unexpected: {why}")]
    Unexpected { why: String },
    /// A write made over another version than the file's: someone else
    /// changed it (or made it) first. Read it again and redo the edit.
    #[error("{path} changed elsewhere first")]
    Conflict {
        path: String,
        /// Its hash now (none: it isn't there).
        now: Option<String>,
    },
}

/// Told each change, on the page's one thread.
pub type OnChange = Box<dyn FnMut(Change)>;

/// Changes keep coming until this is dropped.
pub struct Subscription(Option<Box<dyn FnOnce()>>);

impl Subscription {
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

/// Drive, as Studio reads it from a browser. Single-threaded: a page.
#[allow(async_fn_in_trait, reason = "used generically, on one thread")]
pub trait DriveAccess {
    /// Who is signed in, their orgs, and where to sign in.
    async fn session(&self) -> Result<Session, DriveError>;

    /// `folder`'s entries, one level (`None`: the tree's top).
    async fn list(&self, org: &OrgId, folder: Option<&DocPath>) -> Result<Listing, DriveError>;

    /// A file, whole.
    async fn read(&self, org: &OrgId, path: &DocPath) -> Result<Vec<u8>, DriveError>;

    /// A file, whole and Drive's own, however long it takes: never a copy the
    /// device had kept in its place.
    async fn read_through(&self, org: &OrgId, path: &DocPath) -> Result<Vec<u8>, DriveError> {
        self.read(org, path).await
    }

    /// How many answers so far were what the device had kept, given in place
    /// of Drive's: the same before and after some calls, they are all Drive's own.
    fn stood_in(&self) -> usize {
        0
    }

    /// The hash a file that is `bytes` is listed with: what was read is of
    /// that version, whatever a listing asked for earlier or later says.
    fn hash_of(&self, bytes: &[u8]) -> String;

    /// Bytes of a file: clipped at its end, empty past it.
    async fn range(&self, org: &OrgId, path: &DocPath, range: ByteRange) -> Result<Vec<u8>, DriveError>;

    /// A signed URL for the media with content `hash`.
    async fn media_url(&self, org: &OrgId, hash: &str) -> Result<SignedUrl, DriveError>;

    /// Each change to a file in `folder` (one level), until dropped.
    fn subscribe(&self, org: &OrgId, folder: &DocPath, changed: OnChange) -> Subscription;

    /// What `link` opens; its files then read through this same service.
    async fn open_share(&self, link: &ShareLink) -> Result<Shared, DriveError>;

    /// `path` is `bytes` now, if it is still at `base` (its hash as listed
    /// or last written here; none: it must not be there yet). Its new hash.
    /// Subscribers to its folder are told, here and on every device.
    ///
    /// # Errors
    ///
    /// [`DriveError::Conflict`] when it isn't at `base`; refused when
    /// nobody is signed in (a share link writes nothing yet).
    async fn write(&self, org: &OrgId, path: &DocPath, bytes: Vec<u8>, base: Option<&str>) -> Result<String, DriveError>;

    /// The notes on `path`, one of `link`'s files.
    async fn comments(&self, link: &ShareLink, path: &DocPath) -> Result<Vec<Comment>, DriveError>;

    /// A note on `path`, one of `link`'s files, by `name`, at `at_ms` into
    /// it (none: the whole file). Its id.
    async fn comment(&self, link: &ShareLink, path: &DocPath, name: &str, body: &str, at_ms: Option<i64>) -> Result<String, DriveError>;

    /// The org's projects.
    ///
    /// # Errors
    ///
    /// Refused when nobody is signed in ([`DriveError::SignedOut`]), or the
    /// drive was opened with a share link (`Denied`); so are all of the project and
    /// link calls below.
    async fn projects(&self, org: &OrgId) -> Result<Vec<ProjectInfo>, DriveError>;

    /// A new project named `name`, a `kind` (schema.org; empty: `Project`),
    /// whose parts are the tree folders `parts`.
    async fn create_project(&self, org: &OrgId, name: &str, kind: &str, parts: &[DocPath]) -> Result<ProjectInfo, DriveError>;

    /// `project`'s tree parts are `parts` now (each labelled by its
    /// folder's name); parts kept keep their ids, so links stay good.
    ///
    /// # Errors
    ///
    /// [`DriveError::NotFound`] for an unknown project.
    async fn set_parts(&self, org: &OrgId, project: &str, parts: &[DocPath]) -> Result<(), DriveError>;

    /// The app document `doc` is in `project` (`on`), or taken out.
    ///
    /// # Errors
    ///
    /// [`DriveError::NotFound`] for an unknown project.
    async fn link_doc(&self, org: &OrgId, project: &str, doc: &str, on: bool) -> Result<(), DriveError>;

    /// A new share link for `request.project`, its token a random UUID.
    ///
    /// # Errors
    ///
    /// [`DriveError::NotFound`] for an unknown project.
    async fn create_share(&self, org: &OrgId, request: &ShareRequest) -> Result<ShareLink, DriveError>;

    /// `project`'s share links, newest first.
    ///
    /// # Errors
    ///
    /// [`DriveError::NotFound`] for an unknown project.
    async fn shares(&self, org: &OrgId, project: &str) -> Result<Vec<ShareInfo>, DriveError>;

    /// The link `token` is gone: it opens nothing from now on.
    ///
    /// # Errors
    ///
    /// [`DriveError::NotFound`] for a token that isn't a link of the org.
    async fn remove_share(&self, org: &OrgId, token: &str) -> Result<(), DriveError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_inside_the_tree_or_refused() {
        assert_eq!(
            DocPath::new("Studio/Setlists/Recital.setlist").unwrap().as_str(),
            "Studio/Setlists/Recital.setlist"
        );
        for bad in ["", "/Songs/a", "Songs//a", "Songs/../../etc", "./Songs", "Songs/"] {
            assert_eq!(DocPath::new(bad), None, "{bad}");
        }
        let studio = DocPath::new("Studio").unwrap();
        assert!(DocPath::new("Studio/Songs").unwrap().is_in(&studio));
        assert!(!DocPath::new("Studious").unwrap().is_in(&studio));
        assert_eq!(studio.join("Songs").unwrap().as_str(), "Studio/Songs");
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
        let shared: Shared =
            serde_json::from_str(r#"{"org":"cbu","project":{"id":"p1","name":"Recital"},"level":"view","files":[{"part":"charts","path":"Setlists/Recital.setlist"}]}"#).unwrap();
        assert_eq!((shared.expires, shared.files[0].size), (None, 0));
    }

    #[test]
    fn a_share_request_and_a_project_read_with_their_defaults() {
        let request: ShareRequest = serde_json::from_str(r#"{"project":"p1","level":"view","person":"bass"}"#).unwrap();
        assert_eq!(
            (request.person.as_deref(), request.download, request.expires, request.kinds.len()),
            (Some("bass"), false, None, 0)
        );
        let project: ProjectInfo =
            serde_json::from_str(r#"{"id":"p1","name":"Recital","kind":"MusicEvent","parts":["Studio/Setlists"]}"#).unwrap();
        assert_eq!((project.parts[0].as_str(), project.docs.len()), ("Studio/Setlists", 0));
    }
}
