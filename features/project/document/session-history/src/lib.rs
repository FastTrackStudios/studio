//! The session folder: the project's history kept on disk, and the text
//! written from it. Does the job of `project::Project`, as
//! `project-document` does in memory; only an assembly depends on it.
//!
//! ```text
//! Song/
//!   .session-history   the source of truth: the project's Loro document as an
//!                      append-only list of updates, snapshots, and save points
//!                      (Turso, embedded, one local file; nothing leaves it)
//!   Song.session       the project as text (`session-text`), written on save
//!   media/ …           the media, beside them, as the media store finds it
//! ```
//!
//! Every step is appended to the history as it happens. Saving writes the
//! text and notes which update it was written at, with the text's hash.
//! Opening a folder:
//!
//! - **history, and a `.session` whose hash is the last save's**: the history.
//! - **history, and a `.session` that's changed** (edited by hand, or by a
//!   script): the history, then the text imported on top as one undo step.
//! - **a `.session` and no history**: a new history built from the text (one step).
//! - **neither**: a new, empty session.
//!
//! Without a folder it's a document in memory, as `project-document` is.
#![expect(
    clippy::result_large_err,
    reason = "SessionError says where and why a session did not read or write"
)]

mod kept;
mod store;
#[cfg(test)]
mod tests;
mod writer;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use loro_project::LoroProject;
use project::{ProjectAction, ProjectError, ProjectState};
use session_text::TextError;
use track::{TrackAction, TrackError, Tracks};

use store::Store;
pub use store::{Checkpoint, SNAPSHOT_EVERY, SavePoint, StoreError, hash_of};
use sync::{SyncError, Update, Version};

/// The history's file name, in the session folder.
pub const HISTORY: &str = ".session-history";
/// The text's extension: `<name>.session`.
pub const EXTENSION: &str = "session";

/// Something that wants to know the project changed: the engine.
type Follower = Box<dyn Fn(&ProjectState) + Send + Sync>;

/// A session: the document, and the folder it's kept in. Cloning it is
/// another handle on the same session.
#[derive(Clone)]
pub struct SessionHistory {
    shared: Arc<Shared>,
}

struct Shared {
    inner: Mutex<Inner>,
    /// The open folder as the last change left it, copied out as each
    /// lets go of `inner` ([`HeldInner`]): what [`SessionHistory::folder`]
    /// reads. `inner` is held across disk work (a save, a restore, an
    /// open), and a window asks every frame.
    folder_now: Mutex<Option<PathBuf>>,
    /// Songs made ready to open ([`SessionHistory::prepare`]), by folder:
    /// each opened whole, its project worked out. Opening one swaps it in.
    prepared: Mutex<std::collections::HashMap<PathBuf, Prepared>>,
    /// The project as the followers were last told it: the open song's,
    /// kept so swapping it out works nothing out.
    told: Mutex<Option<ProjectState>>,
    /// Held while a folder is read from disk (made ready, or opened not
    /// ready): one reading at a time, so a song made ready never races its
    /// own opening.
    reading: Mutex<()>,
    followers: Mutex<Vec<Follower>>,
    /// While a group (a named history step) is open: since when, and
    /// whether a change is waiting to be told.
    held: Mutex<Held>,
    /// How many times a folder has been opened: what changes when the song
    /// does ([`SessionHistory::opens`]).
    opens: std::sync::atomic::AtomicU64,
    /// How many times this session wrote its text ([`SessionHistory::save`]):
    /// a song made ready whose text changed by its own save isn't stale.
    saves: std::sync::atomic::AtomicU64,
}

/// A session's `inner`, held: as it's let go, the folder it leaves open is
/// copied to `folder_now`, read without waiting for whoever holds `inner`.
struct HeldInner<'a> {
    inner: MutexGuard<'a, Inner>,
    folder_now: &'a Mutex<Option<PathBuf>>,
}

impl core::ops::Deref for HeldInner<'_> {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.inner
    }
}

impl core::ops::DerefMut for HeldInner<'_> {
    fn deref_mut(&mut self) -> &mut Inner {
        &mut self.inner
    }
}

impl Drop for HeldInner<'_> {
    fn drop(&mut self) {
        let now = self.inner.folder.as_ref().map(|folder| &folder.path);
        let mut published = self.folder_now.lock().unwrap_or_else(PoisonError::into_inner);
        if published.as_ref() != now {
            *published = now.cloned();
        }
    }
}

/// Change notices held while a group is open, told once when it closes:
/// a batch of twenty edits is one rebuild for whoever follows, not twenty.
#[derive(Default)]
struct Held {
    since: Option<std::time::Instant>,
    waiting: bool,
}

/// A group open longer than this tells its changes anyway: one never
/// closed doesn't leave the followers behind for good.
const HOLD_AT_MOST: std::time::Duration = std::time::Duration::from_secs(60);

/// A song opened ahead: the document (a session of its own, which
/// [`SessionHistory::song`] hands out to read and edit while another song
/// is open), its project as it was worked out, and its text file as it was
/// then (a text changed since, by anyone but this document's own save, is
/// read again on opening, by the rules above, not swapped in stale).
struct Prepared {
    doc: SessionHistory,
    state: ProjectState,
    /// The document's version when `state` was worked out: edited since,
    /// it's worked out again.
    version: Vec<u8>,
    text: Option<(u64, std::time::SystemTime)>,
    /// The document's saves when `text` was stamped.
    saves: u64,
    /// Opened to be edited ([`SessionHistory::song`]): kept when the
    /// setlist's songs are forgotten, so an edit not yet saved isn't lost.
    pinned: bool,
}

impl Prepared {
    /// `inner` as read from its folder, ready, its text stamped as it was
    /// before the reading (`text`): a write while it was read leaves the
    /// stamp behind the file, so the copy counts as stale and is read
    /// again, never as fresh with the text before.
    fn read(inner: Inner, state: ProjectState, text: Option<(u64, std::time::SystemTime)>) -> Prepared {
        Prepared {
            text,
            ..Prepared::new(inner, state)
        }
    }

    /// `inner`, ready, its project `state` as it is now.
    fn new(inner: Inner, state: ProjectState) -> Prepared {
        let version = inner.doc.version();
        let text = inner.folder.as_ref().and_then(|folder| stamp(&folder.text_file()));
        Prepared {
            doc: SessionHistory::holding(inner),
            state,
            version,
            text,
            saves: 0,
            pinned: false,
        }
    }

    /// Its project as it is now: as worked out, unless edited since.
    fn state(&self) -> ProjectState {
        let inner = self.doc.inner();
        if inner.doc.version() == self.version {
            self.state.clone()
        } else {
            inner.doc.state()
        }
    }

    /// Whether its text on disk is still what it was made ready from (or
    /// what it saved itself).
    fn fresh(&self) -> bool {
        self.doc.saves() != self.saves || self.doc.inner().folder.as_ref().and_then(|folder| stamp(&folder.text_file())) == self.text
    }
}

/// A text file's length and when it was last written: whether it changed.
fn stamp(file: &Path) -> Option<(u64, std::time::SystemTime)> {
    let meta = fs::metadata(file).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

struct Inner {
    doc: LoroProject,
    /// Which document this is ([`SessionHistory::document`]): made with it,
    /// kept with it while it's ready elsewhere.
    id: u64,
    folder: Option<Folder>,
    /// The history's steps and marks, and the song's versions (`kept`).
    kept: kept::Kept,
}

struct Folder {
    path: PathBuf,
    name: String,
    /// The history file, written on a thread of its own: an edit never
    /// waits for the disk.
    store: writer::Writer,
    /// What's been queued for the history file (encoded version), so what's
    /// appended is exactly what it lacks.
    kept: Vec<u8>,
    /// What the history file is known to have: where appending starts
    /// again after a write that failed.
    confirmed: std::sync::Arc<Mutex<Vec<u8>>>,
    /// Set by an append that failed; the next change appends from
    /// `confirmed`, so nothing is lost.
    append_failed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Updates appended since the last snapshot: one is taken every
    /// [`SNAPSHOT_EVERY`].
    since_snapshot: i64,
    /// The light show the song plays, kept in its own file
    /// (`Ignition/<name>.ignition`, `session_text::light_show`); none
    /// when the song's text holds its lighting itself.
    show: Option<String>,
    /// The song's text and its show's file as they were last read or
    /// written here.
    seen: Stamps,
}

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// A song's text file and its light show's, each as [`stamp`] has it.
type Stamps = [Option<Stamp>; 2];
type Stamp = (u64, std::time::SystemTime);

/// How a folder was opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opened {
    /// Its history, as the text last saved from it says.
    History,
    /// Its history, and the text changed since it was saved, imported on
    /// top: this many actions, one undo step.
    HistoryAndText { actions: usize },
    /// No history: one built from the text, as one step.
    Text,
    /// Neither: a new, empty session.
    New,
}

/// Why a session couldn't be opened, saved or imported.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("{path}: {why}")]
    File { path: String, why: std::io::Error },
    #[error("{path}: {why}")]
    History { path: String, why: StoreError },
    #[error("the history in {path} doesn't read as a project: {why}")]
    NotAHistory { path: String, why: String },
    #[error("{path}, {error}")]
    Text { path: String, error: TextError },
    #[error("{path} is a session already")]
    AlreadyASession { path: String },
    #[error("there's no session folder open: open or make one first")]
    NoFolder,
    #[error("{path}'s changes were refused: {why}")]
    Refused { path: String, why: ProjectError },
    #[error("{path} is a song old Studio saved: import it into a new session folder (it is left as it is)")]
    OldStudio { path: String },
    #[error("`{name}` can't be a light show's name: give it a name that's a file name")]
    ShowName { name: String },
}

/// Whether `folder` holds a song old Studio saved, which a session must
/// never be opened over (opening writes `.session-history`): its song
/// store (a `.session` that is SQLite), the old pair's `.fts-session`, or
/// a Styx folder (`objects/` beside a manifest). `old-session` reads them.
fn old_studio(folder: &Path) -> bool {
    use std::io::Read as _;
    let Ok(entries) = fs::read_dir(folder) else { return false };
    let mut manifest = false;
    for path in entries.filter_map(|entry| entry.ok().map(|entry| entry.path())) {
        let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default();
        if path.is_file() && extension == "fts-session" {
            return true;
        }
        if path.is_file() && extension == EXTENSION {
            let mut head = [0u8; 16];
            if fs::File::open(&path).and_then(|mut file| file.read_exact(&mut head)).is_ok() && &head == b"SQLite format 3\0" {
                return true;
            }
        }
        manifest |= path.is_file() && (extension == EXTENSION || extension == "daw");
    }
    manifest && folder.join("objects").is_dir()
}

fn shown(path: &Path) -> String {
    path.display().to_string()
}

fn file_error(path: &Path) -> impl FnOnce(std::io::Error) -> SessionError + '_ {
    move |why| SessionError::File { path: shown(path), why }
}

/// `text` written to `file` beside it then moved over it, so a crash never
/// leaves half a file.
pub fn write_whole(file: &Path, text: &str) -> Result<(), SessionError> {
    let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let partial = file.with_file_name(format!(".{name}.partial"));
    fs::write(&partial, text).map_err(file_error(&partial))?;
    fs::rename(&partial, file).map_err(file_error(file))
}

fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(i64::MAX))
}

/// A song's text made whole (`session_text::light_show::whole`).
fn song_text(file: &Path, raw: &str) -> Result<(Option<String>, String), SessionError> {
    session_text::light_show::whole(file, raw).map_err(unread)
}

fn unread(why: session_text::light_show::Unread) -> SessionError {
    use session_text::light_show::Unread;
    match why {
        Unread::File { path, why } => SessionError::File { path: shown(&path), why },
        Unread::Text { path, error } => SessionError::Text { path: shown(&path), error },
    }
}

/// A song's text file read whole: the song with the light show it plays.
/// What anything reading a song's `.session` without opening it reads.
///
/// # Errors
///
/// A file that isn't there or doesn't read, or a show file that isn't
/// session text.
pub fn read_text(file: &Path) -> Result<String, SessionError> {
    session_text::light_show::read_whole(file).map_err(unread)
}

fn history_error(path: &Path) -> impl FnOnce(StoreError) -> SessionError + '_ {
    move |why| SessionError::History { path: shown(path), why }
}

/// A peer id no other opening has: from the process's random hash keys,
/// so no new dependency for it.
pub fn fresh_peer() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(std::process::id().into());
    // Loro's peer ids are below 2^64 - 1 (its own "no peer").
    hasher.finish() >> 1
}

/// A document's id, different from every other this process makes and,
/// with its random start, from another process's: what a session's frames
/// are tagged with, so two songs' documents are never merged.
pub(crate) fn fresh_document() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    // layout:allow(static) one count per process: every document opened gets the next
    static MADE: AtomicU64 = AtomicU64::new(0);
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(std::process::id().into());
    hasher.write_u64(MADE.fetch_add(1, Ordering::Relaxed));
    hasher.finish()
}

/// A folder's name: what its text file is called.
fn name_of(folder: &Path) -> String {
    folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "session".into())
}

impl SessionHistory {
    /// A new, empty session in memory, with no folder. `peer` is different
    /// on every device and for every person. A folder opened later gets a
    /// peer of its own.
    pub fn new(peer: u64) -> SessionHistory {
        SessionHistory::holding(Inner::empty(peer))
    }

    /// A session holding `inner`.
    fn holding(inner: Inner) -> SessionHistory {
        SessionHistory {
            shared: Arc::new(Shared {
                folder_now: Mutex::new(inner.folder.as_ref().map(|folder| folder.path.clone())),
                inner: Mutex::new(inner),
                prepared: Mutex::new(std::collections::HashMap::new()),
                told: Mutex::new(None),
                reading: Mutex::new(()),
                followers: Mutex::new(Vec::new()),
                held: Mutex::new(Held::default()),
                opens: std::sync::atomic::AtomicU64::new(0),
                saves: std::sync::atomic::AtomicU64::new(0),
            }),
        }
    }

    fn inner(&self) -> HeldInner<'_> {
        HeldInner {
            inner: self.shared.inner.lock().unwrap_or_else(PoisonError::into_inner),
            folder_now: &self.shared.folder_now,
        }
    }

    /// Call `follower` with the project after every change: an action, an
    /// undo, a folder opened.
    pub fn on_change(&self, follower: impl Fn(&ProjectState) + Send + Sync + 'static) {
        self.shared
            .followers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Box::new(follower));
    }

    /// A group opened: its changes are told when it closes.
    pub(crate) fn hold(&self) {
        let mut held = self.shared.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.since.get_or_insert_with(std::time::Instant::now);
    }

    /// A group closed: what changed in it is told now, once.
    pub(crate) fn release(&self) {
        let waiting = {
            let mut held = self.shared.held.lock().unwrap_or_else(PoisonError::into_inner);
            held.since = None;
            std::mem::take(&mut held.waiting)
        };
        if waiting {
            self.tell();
        }
    }

    fn changed(&self) {
        {
            let mut held = self.shared.held.lock().unwrap_or_else(PoisonError::into_inner);
            if held.since.is_some_and(|since| since.elapsed() < HOLD_AT_MOST) {
                held.waiting = true;
                return;
            }
            held.waiting = false;
        }
        self.tell();
    }

    fn tell(&self) {
        let followers = self.shared.followers.lock().unwrap_or_else(PoisonError::into_inner);
        if followers.is_empty() {
            return;
        }
        let project = {
            let _span = tracing::info_span!("history.state").entered();
            self.state()
        };
        let _span = tracing::info_span!("history.followers", count = followers.len()).entered();
        for follower in followers.iter() {
            follower(&project);
        }
        *self.shared.told.lock().unwrap_or_else(PoisonError::into_inner) = Some(project);
    }

    /// The followers told `project`, the project now (a prepared song's,
    /// worked out when it was made ready).
    fn tell_state(&self, project: &ProjectState) {
        let followers = self.shared.followers.lock().unwrap_or_else(PoisonError::into_inner);
        let _span = tracing::info_span!("history.followers", count = followers.len()).entered();
        for follower in followers.iter() {
            follower(project);
        }
        *self.shared.told.lock().unwrap_or_else(PoisonError::into_inner) = Some(project.clone());
    }

    fn prepared(&self) -> MutexGuard<'_, std::collections::HashMap<PathBuf, Prepared>> {
        self.shared.prepared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The key a folder is prepared under: itself, as the disk names it.
    fn key(folder: &Path) -> PathBuf {
        fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf())
    }

    /// Open the session in `folder` ahead, as [`open`](Self::open) would,
    /// and keep it ready: opening it later swaps it in, with nothing read
    /// or worked out then. The open folder isn't touched; one prepared
    /// already is left as it is.
    #[tracing::instrument(skip(self), fields(folder = %folder.display()))]
    pub fn prepare(&self, folder: &Path) -> Result<(), SessionError> {
        let key = Self::key(folder);
        let _reading = self.shared.reading.lock().unwrap_or_else(PoisonError::into_inner);
        if self.prepared().contains_key(&key) || self.folder().is_some_and(|open| Self::key(&open) == key) {
            return Ok(());
        }
        let ready = self.read_ready(folder)?;
        self.prepared().entry(key).or_insert(ready);
        Ok(())
    }

    /// The session in `folder` read and made ready, its text stamped
    /// first ([`Prepared::read`]).
    fn read_ready(&self, folder: &Path) -> Result<Prepared, SessionError> {
        let text = stamp(&folder.join(format!("{}.{EXTENSION}", name_of(folder))));
        let before = self.inner().kept.files.clone();
        let (inner, _) = Self::read(folder, &before)?;
        let state = inner.doc.state();
        Ok(Prepared::read(inner, state, text))
    }

    /// The songs made ready dropped (another setlist opened), but for those
    /// opened to be edited ([`song`](Self::song)).
    pub fn forget_prepared(&self) {
        self.prepared().retain(|_, prepared| prepared.pinned);
    }

    /// A prepared song's project, as it was made ready, left, or edited since.
    pub fn prepared_state(&self, folder: &Path) -> Option<ProjectState> {
        self.prepared().get(&Self::key(folder)).map(Prepared::state)
    }

    /// The song in `folder`, to read and edit while another is open: the
    /// copy made ready (for the setlist, gapless), or, when it isn't, its
    /// document alone read from disk now and kept ready in the same place.
    /// One copy of a song, whichever way it's reached: opening it later
    /// swaps this copy in, edits and all, and a song made ready later isn't
    /// read again. Its own history, undo and save; nothing it does is told
    /// to this session's followers (the open song's players). `None` when
    /// `folder` is the song open here: edit it as the open one.
    #[tracing::instrument(skip(self), fields(folder = %folder.display()))]
    pub fn song(&self, folder: &Path) -> Result<Option<SessionHistory>, SessionError> {
        let key = Self::key(folder);
        if self.folder().is_some_and(|open| Self::key(&open) == key) {
            return Ok(None);
        }
        {
            let mut prepared = self.prepared();
            if let Some(ready) = prepared.get_mut(&key).filter(|ready| ready.fresh()) {
                ready.pinned = true;
                return Ok(Some(ready.doc.clone()));
            }
        }
        let _reading = self.shared.reading.lock().unwrap_or_else(PoisonError::into_inner);
        // Opened here while this waited for the reading.
        if self.folder().is_some_and(|open| Self::key(&open) == key) {
            return Ok(None);
        }
        // A stale copy (its text written since by someone else) goes first:
        // its history file is read again, never open twice.
        self.prepared().remove(&key);
        let mut ready = self.read_ready(folder)?;
        ready.pinned = true;
        let doc = ready.doc.clone();
        self.prepared().insert(key, ready);
        Ok(Some(doc))
    }

    /// The songs opened to be edited while another is open
    /// ([`song`](Self::song)), by folder.
    pub fn songs_edited(&self) -> Vec<PathBuf> {
        self.prepared()
            .iter()
            .filter(|(_, prepared)| prepared.pinned)
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// How many times this session wrote its text.
    pub fn saves(&self) -> u64 {
        self.shared.saves.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// What this session holds, taken out (an empty document left): a song
    /// made ready, swapped in where it's opened.
    fn take_inner(&self) -> Inner {
        std::mem::replace(&mut *self.inner(), Inner::empty(fresh_peer()))
    }

    /// The prepared songs' folders.
    pub fn prepared_folders(&self) -> Vec<PathBuf> {
        self.prepared().keys().cloned().collect()
    }

    /// Opened the way [`open`](Self::open) opens it, not yet in place.
    fn read(folder: &Path, before: &project_file::ProjectFile) -> Result<(Inner, Opened), SessionError> {
        if !folder.join(HISTORY).exists() && old_studio(folder) {
            return Err(SessionError::OldStudio { path: shown(folder) });
        }
        fs::create_dir_all(folder).map_err(file_error(folder))?;
        let history = folder.join(HISTORY);
        let had_history = history.exists();
        let store = Store::open(&history).map_err(history_error(&history))?;
        // A peer of its own for each opening: what the history already
        // holds is then another peer's, never a step this copy's undo takes back.
        let mut doc = LoroProject::new(fresh_peer());
        // Whether the history holds nothing: a text beside it is then the song.
        let mut blank = true;
        if had_history {
            let stored = store.load().map_err(history_error(&history))?;
            let all: Vec<Vec<u8>> = stored.snapshot.into_iter().chain(stored.updates).collect();
            blank = all.is_empty();
            if !blank {
                doc.import_all(&all).map_err(|why| SessionError::NotAHistory {
                    path: shown(&history),
                    why: why.to_string(),
                })?;
            }
        }
        let since_snapshot = store
            .last_update()
            .and_then(|last| Ok(last - store.last_snapshot()?))
            .map_err(history_error(&history))?;
        let mut folder = Folder::new(folder, store, doc.version(), since_snapshot);
        let text_file = folder.text_file();
        let read = stamp(&text_file);
        let raw = match fs::read_to_string(&text_file) {
            // Left empty by a computer that lost its power: the history has the song.
            Ok(raw) if raw.trim().is_empty() && !blank => None,
            Ok(raw) => Some(raw),
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => None,
            Err(why) => {
                return Err(SessionError::File {
                    path: shown(&text_file),
                    why,
                });
            }
        };
        let opened = match (had_history, raw) {
            (_, Some(raw)) => match folder.take_in(&mut doc, &raw, read, blank)? {
                None => Opened::History,
                Some(actions) if had_history => Opened::HistoryAndText { actions },
                Some(_) => Opened::Text,
            },
            (true, None) => Opened::History,
            (false, None) => Opened::New,
        };
        let kept = kept::Kept::load(&folder, doc.version(), before).map_err(history_error(&history))?;
        Ok((
            Inner {
                doc,
                id: fresh_document(),
                folder: Some(folder),
                kept,
            },
            opened,
        ))
    }

    /// The project as it is now.
    pub fn state(&self) -> ProjectState {
        self.inner().doc.state()
    }

    /// The folder open, if one is.
    pub fn folder(&self) -> Option<PathBuf> {
        self.shared.folder_now.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Which document is open: another for every song or session opened
    /// (the same again for one made ready and gone back to, edits and all).
    /// The session tags its frames with it: a copy of one song never takes
    /// in another's (`session_link::link::Link`).
    pub fn document(&self) -> u64 {
        self.inner().id
    }

    /// [`SessionHistory::document`] when the session is a folder's (a song
    /// opened): a blank one, or one joining another's, is anyone's.
    pub fn document_of_folder(&self) -> Option<u64> {
        let inner = self.inner();
        inner.folder.as_ref().map(|_| inner.id)
    }

    /// [`SessionHistory::document_of_folder`] and the folder's name, unless
    /// the session is being changed right now (then `None`, never waiting:
    /// for telemetry read from anywhere, a transport move made mid-change).
    pub fn document_now(&self) -> Option<(u64, String)> {
        let inner = self.shared.inner.try_lock().ok()?;
        inner.folder.as_ref().map(|folder| (inner.id, folder.name.clone()))
    }

    /// The text file the open folder saves to.
    pub fn text_file(&self) -> Option<PathBuf> {
        self.inner().folder.as_ref().map(Folder::text_file)
    }

    /// The light show the song plays from its own file, if it does, and
    /// every show in its `Ignition/` folder.
    pub fn light_shows(&self) -> Option<(Option<String>, Vec<String>)> {
        let inner = self.inner();
        let folder = inner.folder.as_ref()?;
        Some((folder.show.clone(), session_text::light_show::shows(&folder.path)))
    }

    /// Play the light show `name`: its file's lighting in place of the
    /// song's, as one undo step, and the song saved naming it. A name with
    /// no file yet keeps the lighting the song has and saves it under that
    /// name (a new show, or the song's own lighting given a file). Gives
    /// how many actions it took.
    #[tracing::instrument(skip(self))]
    pub fn choose_light_show(&self, name: &str) -> Result<usize, SessionError> {
        let name = name.trim();
        if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
            return Err(SessionError::ShowName { name: name.to_owned() });
        }
        // The show it played keeps what was changed in it.
        self.save()?;
        let count = {
            let mut inner = self.inner();
            let folder = inner.folder.as_ref().ok_or(SessionError::NoFolder)?;
            let show_file = session_text::light_show::file(&folder.path, name);
            let state = inner.doc.state();
            let actions = match fs::read_to_string(&show_file) {
                Ok(show) => {
                    let (song, _) = session_text::light_show::split(&state);
                    let text = |error| SessionError::Text {
                        path: shown(&show_file),
                        error,
                    };
                    let joined = session_text::light_show::join(&session_text::to_text(&song), &show).map_err(text)?;
                    session_text::import(&joined, &state).map_err(text)?
                }
                Err(why) if why.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Err(why) => {
                    return Err(SessionError::File {
                        path: shown(&show_file),
                        why,
                    });
                }
            };
            if !actions.is_empty() {
                inner.doc.execute_all(&actions).map_err(|why| SessionError::Refused {
                    path: shown(&show_file),
                    why,
                })?;
            }
            let Inner { doc, folder, .. } = &mut *inner;
            let folder = folder.as_mut().ok_or(SessionError::NoFolder)?;
            folder.keep(doc);
            folder.show = Some(name.to_owned());
            folder.seen = folder.stamps();
            actions.len()
        };
        self.changed();
        self.save()?;
        Ok(count)
    }

    /// Run actions as one step, kept in the history as it happens.
    pub fn execute_all(&self, actions: &[ProjectAction]) -> Result<(), ProjectError> {
        {
            let mut inner = self.inner();
            inner.doc.execute_all(actions)?;
            inner.keep();
        }
        self.changed();
        Ok(())
    }

    /// A blank session in place of what's open, its history let go: for an
    /// app that keeps its songs itself, and has the next one played as the
    /// first was.
    pub fn start_over(&self) {
        let last = std::mem::replace(&mut *self.inner(), Inner::empty(fresh_peer()));
        self.changed();
        drop(last);
    }

    /// Make a new session in `folder` (made if it isn't there) and open it.
    /// Refused if the folder holds a session already.
    #[tracing::instrument(skip(self), fields(folder = %folder.display()))]
    pub fn create(&self, folder: &Path) -> Result<Opened, SessionError> {
        let text = folder.join(format!("{}.{EXTENSION}", name_of(folder)));
        for path in [folder.join(HISTORY), text] {
            if path.exists() {
                return Err(SessionError::AlreadyASession { path: shown(folder) });
            }
        }
        fs::create_dir_all(folder).map_err(file_error(folder))?;
        self.open(folder)
    }

    /// How many times a folder has been opened in this session's life: an
    /// engine compares it to run a song's on-open steps once per song
    /// however it was opened (a setlist's switch opens the folder here).
    pub fn opens(&self) -> u64 {
        self.shared.opens.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Open the session in `folder` by the rules above, in place of
    /// whatever was open. Its media is the folder's. One made ready
    /// ([`prepare`](Self::prepare)) is swapped in, and the one it replaces
    /// kept ready in its place (as it is, edits and all), so going back is
    /// a swap too.
    #[tracing::instrument(skip(self), fields(folder = %folder.display()))]
    pub fn open(&self, folder: &Path) -> Result<Opened, SessionError> {
        let key = Self::key(folder);
        // Ready, unless its text was written since (then read by the rules).
        let ready = self.prepared().remove(&key).filter(Prepared::fresh);
        if let Some(ready) = ready {
            let state = ready.state();
            let mut inner = ready.doc.take_inner();
            let outgoing = {
                let mut current = self.inner();
                inner.kept.reopened(&current.kept.files);
                std::mem::replace(&mut *current, inner)
            };
            if let Some(path) = outgoing.folder.as_ref().map(|folder| Self::key(&folder.path)) {
                // As last told (every change is told; a group still open
                // works it out).
                let told = self.shared.told.lock().unwrap_or_else(PoisonError::into_inner).take();
                let state = match told {
                    Some(told) if self.shared.held.lock().unwrap_or_else(PoisonError::into_inner).since.is_none() => told,
                    _ => outgoing.doc.state(),
                };
                self.prepared().insert(path, Prepared::new(outgoing, state));
            }
            self.shared.opens.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.tell_state(&state);
            return Ok(Opened::History);
        }
        let reading = self.shared.reading.lock().unwrap_or_else(PoisonError::into_inner);
        // Made ready while this waited for the reading: swapped in after all.
        if self.prepared().contains_key(&key) {
            drop(reading);
            return self.open(folder);
        }
        let before = self.inner().kept.files.clone();
        // What's open written whole first: reopening the same folder reads
        // its history file from a second handle, which a write still on
        // the writer's thread would hold locked.
        self.flush();
        let (inner, opened) = Self::read(folder, &before)?;
        *self.inner() = inner;
        drop(reading);
        self.shared.opens.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.changed();
        Ok(opened)
    }

    /// Wait until the history file holds every change made so far: they're
    /// written on a thread of their own, so an edit never waits for the
    /// disk. Dropping the session waits the same way; another handle on
    /// the same folder reads it whole only after this.
    pub fn flush(&self) {
        if let Some(folder) = &self.inner().folder {
            folder.store.flush();
        }
    }

    /// Write the project as text to `<folder>/<name>.session`, and note in
    /// the history which update it was written at. Gives the file.
    ///
    /// No snapshot: a save adds nothing to the document, and the history
    /// already holds every update. Opening reads the newest snapshot (one
    /// every [`SNAPSHOT_EVERY`] updates) and at most that many updates after
    /// it, saved or not; a snapshot on every save made an agent saving
    /// after each placement keep the whole song again each time (half of
    /// an 84 MB history for a 570 KB song).
    #[tracing::instrument(skip(self))]
    ///
    /// A text changed by something else since it was last read or written (a
    /// sync, an agent, Keyflow) is taken in first, as opening it takes it.
    pub fn save(&self) -> Result<PathBuf, SessionError> {
        if self.take_in_text()? {
            self.changed();
        }
        let mut inner = self.inner();
        let state = inner.doc.state();
        let Inner { doc, folder, .. } = &mut *inner;
        let folder = folder.as_mut().ok_or(SessionError::NoFolder)?;
        folder.keep(doc);
        folder.check()?;
        let file = folder.text_file();
        // The song's text and, when it plays a show of its own file, the
        // show's; the two joined are what the history's save point notes.
        let (text, joined) = match &folder.show {
            Some(name) => {
                let (song, show) = session_text::light_show::split(&state);
                let (song, show) = (session_text::to_text(&song), session_text::to_text(&show));
                let show_file = session_text::light_show::file(&folder.path, name);
                if let Some(dir) = show_file.parent() {
                    fs::create_dir_all(dir).map_err(file_error(dir))?;
                }
                write_whole(&show_file, &show)?;
                let joined = session_text::light_show::join(&song, &show).map_err(|error| SessionError::Text {
                    path: shown(&show_file),
                    error,
                })?;
                (session_text::light_show::choosing(&song, name), joined)
            }
            None => {
                let text = session_text::to_text(&state);
                (text.clone(), text)
            }
        };
        write_whole(&file, &text)?;
        folder.note_save(&joined)?;
        // The history file whole on disk, its log emptied, as of the save.
        folder
            .store
            .store()
            .checkpoint()
            .map_err(history_error(&folder.path.join(HISTORY)))?;
        self.shared.saves.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(file)
    }

    /// The open song's text taken in, if something else changed it since it
    /// was last read or written here. Whether that changed the project.
    fn take_in_text(&self) -> Result<bool, SessionError> {
        let mut inner = self.inner();
        let Inner { doc, folder, kept, .. } = &mut *inner;
        let folder = folder.as_mut().ok_or(SessionError::NoFolder)?;
        if folder.seen == folder.stamps() {
            return Ok(false);
        }
        let file = folder.text_file();
        let read = stamp(&file);
        let raw = match fs::read_to_string(&file) {
            Ok(raw) if raw.trim().is_empty() => return Ok(false),
            Ok(raw) => raw,
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(why) => return Err(SessionError::File { path: shown(&file), why }),
        };
        match folder.take_in(doc, &raw, read, false) {
            Ok(actions) => {
                kept.list_new_versions(folder).map_err(history_error(&folder.path.join(HISTORY)))?;
                Ok(actions.is_some_and(|actions| actions > 0))
            }
            // Not a song's text: kept as it is beside the one saved now.
            Err(SessionError::Text { path, error }) => {
                // Its show doesn't read: what else is new in the song wasn't taken in either.
                let show = folder.show_file().filter(|show| shown(show) == path);
                let song = (show.is_none() || folder.seen[0] != read).then_some(file);
                for unread in [show, song].into_iter().flatten() {
                    let name = unread.file_name().unwrap_or_default().to_string_lossy();
                    let aside = unread.with_file_name(format!("{name}.unread-{}", now_seconds()));
                    fs::copy(&unread, &aside).map_err(file_error(&aside))?;
                    tracing::warn!(session.text = path, session.aside = %aside.display(), %error, "the song's text was changed elsewhere and doesn't read; kept aside");
                }
                Ok(false)
            }
            Err(why) => Err(why),
        }
    }

    /// Import session text from `file`: its differences from the project
    /// now applied as one undo step. The folder's own text file, imported,
    /// counts as saved. Gives how many actions it took.
    #[tracing::instrument(skip(self), fields(file = %file.display()))]
    pub fn import(&self, file: &Path) -> Result<usize, SessionError> {
        let text = read_text(file)?;
        let count = {
            let mut inner = self.inner();
            let actions =
                session_text::import(&text, &inner.doc.state()).map_err(|error| SessionError::Text { path: shown(file), error })?;
            if !actions.is_empty() {
                inner
                    .doc
                    .execute_all(&actions)
                    .map_err(|why| SessionError::Refused { path: shown(file), why })?;
            }
            let Inner { doc, folder, .. } = &mut *inner;
            if let Some(folder) = folder {
                folder.keep(doc);
                folder.check()?;
                let own = fs::canonicalize(file).ok() == fs::canonicalize(folder.text_file()).ok();
                if own {
                    folder.note_save(&text)?;
                }
            }
            actions.len()
        };
        self.changed();
        Ok(count)
    }
}

impl Inner {
    /// A new, empty document in memory, with no folder.
    fn empty(peer: u64) -> Inner {
        let doc = LoroProject::new(peer);
        let version = doc.version();
        Inner {
            doc,
            id: fresh_document(),
            folder: None,
            kept: kept::Kept::untitled("Untitled", version),
        }
    }

    /// Append to the history whatever it lacks.
    fn keep(&mut self) {
        let Inner { doc, folder, .. } = self;
        if let Some(folder) = folder {
            folder.keep(doc);
        }
    }
}

impl Folder {
    fn text_file(&self) -> PathBuf {
        self.path.join(format!("{}.{EXTENSION}", self.name))
    }

    /// A folder's history, `store`, holding the document at `kept`,
    /// `since_snapshot` updates past its last snapshot.
    fn new(path: &Path, store: Store, kept: Vec<u8>, since_snapshot: i64) -> Folder {
        Folder {
            path: path.to_path_buf(),
            name: name_of(path),
            store: writer::Writer::new(store),
            confirmed: std::sync::Arc::new(Mutex::new(kept.clone())),
            kept,
            append_failed: std::sync::Arc::default(),
            since_snapshot,
            show: None,
            seen: Stamps::default(),
        }
    }

    fn show_file(&self) -> Option<PathBuf> {
        let name = self.show.as_ref()?;
        Some(session_text::light_show::file(&self.path, name))
    }

    fn stamps(&self) -> Stamps {
        [stamp(&self.text_file()), self.show_file().as_deref().and_then(stamp)]
    }

    /// The song's text as it is on disk (`raw`) taken into `doc`, as one
    /// step: what was changed in it since the last save, on top of what was
    /// changed here since. How many actions that took; none: it is the last
    /// save's. A `blank` history is made from it whole. `read` is the file's
    /// stamp from before it was read: changed since, it's taken in again.
    ///
    /// Where the two can't both stand (one thing changed in both, the same
    /// new track's number given twice), the text's stands, and the song as it
    /// was here is kept as a version of its own.
    fn take_in(&mut self, doc: &mut LoroProject, raw: &str, read: Option<Stamp>, blank: bool) -> Result<Option<usize>, SessionError> {
        let show = self.show.clone();
        let taken = self.taken_in(doc, raw, read, blank);
        if taken.is_err() {
            // A text that isn't taken doesn't say what the song plays.
            self.show = show;
        }
        taken
    }

    fn taken_in(&mut self, doc: &mut LoroProject, raw: &str, read: Option<Stamp>, blank: bool) -> Result<Option<usize>, SessionError> {
        let history = self.path.join(HISTORY);
        let file = self.text_file();
        let (show, mut text) = song_text(&file, raw)?;
        self.show = show;
        let unread = |error| SessionError::Text { path: shown(&file), error };
        let last = self
            .store
            .store()
            .last_save()
            .map_err(history_error(&history))?
            .map(|save| save.hash);
        let base = match last.as_ref().filter(|_| !blank) {
            Some(hash) => self.store.store().saved_text(hash).map_err(history_error(&history))?,
            None => None,
        };
        let base = base.and_then(|base| session_text::from_text(&base).ok());
        // A show named whose file isn't here (not synced yet, moved): its
        // lighting as last saved stands, never taken away by its absence.
        if !blank && self.show_file().is_some_and(|file| !file.exists()) {
            let (_, show) = session_text::light_show::split(&base.clone().unwrap_or_else(|| doc.state()));
            text = session_text::light_show::join(&text, &session_text::to_text(&show)).map_err(unread)?;
        }
        if !blank && last.as_deref() == Some(hash_of(&text).as_str()) {
            // Another version's save: what this one doesn't know in it, it says
            // here, and never drops at the next save.
            let store = self.store.store();
            if store.read_by().map_err(history_error(&history))?.as_deref() != Some(VERSION) {
                session_text::from_text(&text).map_err(unread)?;
                store.set_read_by(VERSION).map_err(history_error(&history))?;
            }
            self.seen = [read, self.stamps()[1]];
            return Ok(None);
        }
        let now = doc.state();
        let mut both = None;
        if let Some(base) = base {
            let theirs = session_text::import(&text, &base).map_err(unread)?;
            if let Ok(merged) = now.apply_all(&theirs) {
                // The other way round comes to the same: neither undid the other.
                let certain = now == base || {
                    let ours = session_text::import(&session_text::to_text(&now), &base).map_err(unread)?;
                    let text = base.apply_all(&theirs);
                    text.and_then(|text| text.apply_all(&ours)).is_ok_and(|other| other == merged)
                };
                both = Some((theirs, certain));
            }
        }
        let (actions, certain) = match both {
            Some(both) => both,
            None => (session_text::import(&text, &now).map_err(unread)?, false),
        };
        if !certain && !blank {
            let here = session_text::to_text(&now);
            if last.is_some_and(|last| last != hash_of(&here)) {
                let when = now_seconds();
                self.store
                    .store()
                    .put_checkpoint(&Checkpoint {
                        name: format!("Not saved {when}"),
                        at: 0,
                        parent: None,
                        text: here,
                        when,
                    })
                    .map_err(history_error(&history))?;
                tracing::warn!(session.text = %file.display(), session.version = %format!("Not saved {when}"), "a song's text was changed elsewhere where it was edited here; the song as edited here is kept as a version");
            }
        }
        if !actions.is_empty() {
            doc.execute_all(&actions)
                .map_err(|why| SessionError::Refused { path: shown(&file), why })?;
        }
        self.keep(doc);
        self.check()?;
        self.note_save(&text)?;
        self.seen[0] = read;
        Ok(Some(actions.len()))
    }

    /// Queue what the history file lacks of `doc`, and a snapshot every
    /// [`SNAPSHOT_EVERY`] updates, for the writer's thread. After an append
    /// that failed, what's queued starts from what the file is known to
    /// have, so the change is written with the next; [`check`](Self::check)
    /// reports it meanwhile.
    fn keep(&mut self, doc: &LoroProject) {
        use std::sync::atomic::Ordering;
        let version = doc.version();
        let retrying = self.append_failed.swap(false, Ordering::AcqRel);
        if retrying {
            self.kept = self.confirmed.lock().unwrap_or_else(PoisonError::into_inner).clone();
        }
        if version == self.kept {
            return;
        }
        let missing = doc.missing_from(&self.kept);
        self.since_snapshot += 1;
        let snapshot = (self.since_snapshot >= SNAPSHOT_EVERY).then(|| doc.snapshot());
        if snapshot.is_some() {
            self.since_snapshot = 0;
        }
        let (confirmed, failed) = (self.confirmed.clone(), self.append_failed.clone());
        let written = version.clone();
        self.store.write("a change", move |store| {
            let appended = store
                .append(&missing)
                .and_then(|seq| snapshot.map_or(Ok(()), |snapshot| store.snapshot(seq, &snapshot)));
            match &appended {
                Ok(()) => *confirmed.lock().unwrap_or_else(PoisonError::into_inner) = written,
                Err(_) => failed.store(true, Ordering::Release),
            }
            appended
        });
        self.kept = version;
    }

    /// Whether everything is in the history file: every queued write done,
    /// and none failed since one last succeeded.
    fn check(&self) -> Result<(), SessionError> {
        self.store.flush();
        match self.store.failed() {
            Some(why) => Err(SessionError::History {
                path: shown(&self.path.join(HISTORY)),
                why: StoreError::Unwritten(why),
            }),
            None => Ok(()),
        }
    }

    /// `text` is the song's on disk now.
    fn note_save(&mut self, text: &str) -> Result<(), SessionError> {
        self.seen = self.stamps();
        let history = self.path.join(HISTORY);
        let store = self.store.store();
        store.set_read_by(VERSION).map_err(history_error(&history))?;
        let upto = store.last_update().map_err(history_error(&history))?;
        store
            .save_point(upto, &hash_of(text), &format!("{}.{EXTENSION}", self.name), text)
            .map_err(history_error(&history))
    }
}

/// The session's document, to the other copies: what it has, what another
/// copy lacks, and taking in what arrived, which is kept in the history
/// like any step (`sync`'s promises, `tests/sync.rs`).
impl sync::SharedDocument for SessionHistory {
    fn version(&self) -> Version {
        Version(self.inner().doc.version())
    }

    fn updates_since(&self, theirs: Version) -> Result<Option<Update>, SyncError> {
        let missing = self.inner().doc.updates_since(&theirs.0).map_err(|_| SyncError::NotAVersion)?;
        Ok(missing.map(Update))
    }

    fn receive(&self, updates: Vec<Update>) -> Result<(), SyncError> {
        let changes: Vec<Vec<u8>> = updates.into_iter().map(|update| update.0).collect();
        let taken = {
            let mut inner = self.inner();
            let taken = {
                let _span = tracing::info_span!(
                    "history.import",
                    changes = changes.len(),
                    bytes = changes.iter().map(Vec::len).sum::<usize>()
                )
                .entered();
                inner.doc.receive(&changes)
            };
            let _span = tracing::info_span!("history.keep").entered();
            inner.keep();
            taken
        };
        self.changed();
        taken.map_err(|refused| SyncError::NotAnUpdate { index: refused.index })
    }
}

impl project::Project for SessionHistory {
    fn execute(&self, action: ProjectAction) -> Result<(), ProjectError> {
        SessionHistory::execute_all(self, &[action])
    }

    fn execute_all(&self, actions: Vec<ProjectAction>) -> Result<(), ProjectError> {
        SessionHistory::execute_all(self, &actions)
    }

    fn state(&self) -> ProjectState {
        SessionHistory::state(self)
    }

    fn latest(&self) -> project::Latest {
        project::Latest::now(self.state())
    }

    fn begin_group(&self) {
        self.inner().doc.begin_group();
        self.hold();
    }

    fn end_group(&self) {
        self.inner().doc.end_group();
        self.release();
    }
}

impl track::TrackList for SessionHistory {
    fn execute(&self, action: TrackAction) -> Result<(), TrackError> {
        match self.execute_all(&[action.into()]) {
            Ok(()) => Ok(()),
            Err(ProjectError::Track(error)) => Err(error),
            Err(other) => unreachable!("a track action is refused only by the track rule: {other}"),
        }
    }

    fn tracks(&self) -> Tracks {
        self.state().tracks
    }
}

/// Read-only views for tests and tools: the history's own records.
impl SessionHistory {
    /// The last save point, if the open folder has one.
    pub fn last_save(&self) -> Result<Option<SavePoint>, SessionError> {
        let inner = self.inner();
        let folder = inner.folder.as_ref().ok_or(SessionError::NoFolder)?;
        folder.store.store().last_save().map_err(history_error(&folder.path.join(HISTORY)))
    }

    /// The bytes the open folder's history keeps: its updates', and its
    /// snapshots'.
    pub fn history_bytes(&self) -> Result<(u64, u64), SessionError> {
        let inner = self.inner();
        let folder = inner.folder.as_ref().ok_or(SessionError::NoFolder)?;
        folder.store.store().bytes().map_err(history_error(&folder.path.join(HISTORY)))
    }

    /// How many updates the open folder's history holds.
    pub fn update_count(&self) -> Result<i64, SessionError> {
        let inner = self.inner();
        let folder = inner.folder.as_ref().ok_or(SessionError::NoFolder)?;
        folder
            .store
            .store()
            .update_count()
            .map_err(history_error(&folder.path.join(HISTORY)))
    }
}
