//! The session folder: the project's history kept on disk, and the text
//! written from it. Does the job of `project::Project`, as
//! `project-document` does in memory; only an assembly depends on it.
//!
//! ```text
//! Song/
//!   .session-history   the source of truth: the project's Loro document as an
//!                      append-only list of updates, snapshots, and save points
//!                      (Turso, embedded, one local file; nothing leaves it)
//!   Song.session       the project as text (`session-text`), written on save,
//!                      in the file the song was opened from (`own_file`)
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
//! What's changed in a text is read against the save it was made from
//! (`disk`): steps made here since that save stay.
//!
//! Without a folder it's a document in memory, as `project-document` is.
#![expect(
    clippy::result_large_err,
    reason = "SessionError says where and why a session did not read or write"
)]

mod batch;
mod came_back;
mod copies;
pub use copies::{AnotherCopy, CopyError, TakenCopy};
mod disk;
mod first_snapshot;
mod kept;
mod own_file;
mod pending;
mod read_cache;
pub use kept::SongCopied;
pub use pending::Pending;
mod recovery;
mod returned;
pub use recovery::ReadFailure;
mod sorting;
pub use sorting::{Much, SortError, SortedOut, sort_out};
mod store;
#[cfg(test)]
mod tests;
mod writer;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError},
};

pub use loro_project::LoroProject;
use loro_project::{Beginning, Begun};
use project::{ProjectAction, ProjectError, ProjectState};
use session_text::TextError;
use track::{TrackAction, TrackError, Tracks};

use disk::{OnDisk, Stamps, stamp, write_over};
pub use own_file::{copy_into, folder_for, refuse_in_another_songs_folder, song_file};
pub use store::{Checkpoint, SNAPSHOT_EVERY, SavePoint, StoreError, hash_of};
use store::{Store, Written};
use sync::{SyncError, Update, Version};

/// What a song held at one moment ([`SessionHistory::contents`]).
pub type Contents = Begun;

/// How what's said of a song that holds another begins.
pub const ANOTHER_SONG_IN_IT: &str = "Another song is mixed into";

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
    /// Which document is open, copied out the same way.
    which: Mutex<Which>,
    /// Held while the song open and one made ready change places: until it's
    /// let go, the one going out is in neither place.
    switching: Mutex<()>,
    /// Held from when a song is taken out of its place until all of it is in
    /// its file, or it's kept beside: until then, its last edits are only in
    /// the hands of whoever took it. Taken after `reading` and `switching`.
    leaving: Mutex<()>,
    saving: Mutex<()>,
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
    which: &'a Mutex<Which>,
}

/// Which document is open, and those open before it.
struct Which {
    /// The current history file's identity for the recovery writer. Fetch
    /// it with the published path, without waiting behind an import.
    file: Option<FileId>,
    id: u64,
    /// How many times another took the open one's place.
    replaced: u64,
    /// Whether it's anyone's: no folder, and nothing ever done in it.
    blank: bool,
    /// Whether it's our copy of somebody else's session
    /// ([`SessionHistory::follow`]): theirs to keep, not ours.
    theirs: bool,
    /// Whether it was blank as somebody else's session was joined: theirs
    /// from its name on, with what was done in it before that arrived.
    joining: bool,
    /// Whether the session is shared from here: what's open has its name,
    /// with nothing in it yet too.
    shared: bool,
    /// Whether nothing was in it as it was opened here.
    fresh: bool,
    /// The last ones let go: an edit still on its way to one is put there
    /// ([`SessionHistory::receive_of`]).
    left: std::collections::VecDeque<Left>,
    /// Whose beginnings are a document's, the open one's or one's let go:
    /// they were looked at as they came ([`SessionHistory::lets_in`]).
    let_in: std::collections::VecDeque<(u64, std::collections::BTreeSet<u64>)>,
}

/// A document let go.
struct Left {
    id: u64,
    folder: Option<PathBuf>,
    /// [`Which::fresh`], as it was open.
    fresh: bool,
}

/// How many documents let go are remembered ([`Which::left`]).
const LEFT_KEPT: usize = 32;

impl Which {
    fn of(inner: &Inner) -> Which {
        Which {
            id: inner.id,
            file: inner.folder.as_ref().and_then(|folder| folder.file),
            replaced: 0,
            blank: inner.is_blank(),
            theirs: false,
            joining: false,
            shared: false,
            fresh: inner.fresh,
            left: std::collections::VecDeque::new(),
            let_in: std::collections::VecDeque::new(),
        }
    }

    /// `inner` is open now, in place of the one in `folder`, if it's another.
    fn now(&mut self, inner: &Inner, folder: Option<&PathBuf>) {
        self.file = inner.folder.as_ref().and_then(|folder| folder.file);
        if self.id != inner.id {
            if self.left.len() == LEFT_KEPT {
                self.left.pop_front();
            }
            self.left.push_back(Left {
                id: self.id,
                folder: folder.cloned(),
                fresh: self.fresh,
            });
            self.id = inner.id;
            self.fresh = inner.fresh;
            self.replaced += 1;
            self.blank = !self.shared;
            (self.theirs, self.joining) = (false, false);
        }
        self.blank = self.blank && inner.is_blank();
    }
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
        self.which
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .now(&self.inner, published.as_ref());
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
/// is open), and its project as it was worked out. A text changed since, by
/// anyone but this document's own save ([`Folder::seen`]), is taken in as
/// it's opened, by the rules above, not swapped in stale.
struct Prepared {
    doc: SessionHistory,
    state: ProjectState,
    /// The document's version when `state` was worked out: edited since,
    /// it's worked out again.
    version: Vec<u8>,
    /// Opened to be edited ([`SessionHistory::song`]): kept when the
    /// setlist's songs are forgotten, so an edit not yet saved isn't lost.
    pinned: bool,
}

/// A song held here whose folder another song is in now.
struct Gone {
    state: ProjectState,
    version: Vec<u8>,
}

impl Gone {
    /// Its text kept in the folder of `here`, read from where it was, if
    /// `here` hasn't all that was done in it: an older copy put back has
    /// lost nothing by it, and a folder that a sync wrote over has it still.
    /// A new song there says it was renamed, and it's whole by its new name.
    fn keep_beside(&self, here: &Inner) {
        let is_new = here.doc.version().len() <= 1;
        let Some(folder) = here.folder.as_ref().filter(|_| !is_new && !here.doc.includes(&self.version)) else {
            return;
        };
        let file = folder.text_file();
        match disk::write_beside(&file, "replaced", &session_text::to_text(&self.state)) {
            Ok(kept) => {
                tracing::warn!(file = %kept.display(), "another song is in this folder now: the one that was open is kept beside it")
            }
            Err(why) => tracing::warn!(%why, "another song is in this folder now, and the one that was open couldn't be kept beside it"),
        }
    }
}

impl Prepared {
    /// `inner`, ready, its project `state` as it is now.
    fn new(inner: Inner, state: ProjectState) -> Prepared {
        let version = inner.doc.version();
        Prepared {
            doc: SessionHistory::holding(inner),
            state,
            version,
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
}

/// Where a song is in its history: the last step kept, and whether it was
/// edited since (a window's edits are in the song and no step).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SongAt {
    pub revision: u64,
    pub edited_since: bool,
}

struct Inner {
    doc: LoroProject,
    /// Which document this is ([`SessionHistory::document`]): made with it,
    /// kept with it while it's ready elsewhere.
    id: u64,
    folder: Option<Folder>,
    /// Whether nothing was in it as it was opened here.
    fresh: bool,
    /// The history's steps and marks, and the song's versions (`kept`).
    kept: kept::Kept,
}

struct Folder {
    path: PathBuf,
    /// The song's name: its text file's, without the ending.
    name: String,
    /// The text file the song is in ([`own_file`]).
    text: std::ffi::OsString,
    /// Others an earlier version left, put aside at the next save.
    before: own_file::Before,
    /// The history file as the disk numbers it: another at the same path
    /// since is another song ([`Folder::is_replaced`]).
    file: Option<FileId>,
    recovery: Option<String>,
    /// A renamed folder can still accept history writes on the old handle.
    /// Wait for the original path before confirming them to another window.
    away: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The history file, written on a thread of its own: an edit never
    /// waits for the disk.
    store: writer::Writer,
    /// What's been queued for the history file, so what's appended is
    /// exactly what it lacks.
    kept: Upto,
    waiting: batch::Waiting,
    /// The number the last append queued was given.
    last_append: u64,
    /// What the history file is known to have: where appending starts
    /// again after a write that failed.
    confirmed: std::sync::Arc<Mutex<Upto>>,
    /// Set by an append that failed; the next change appends from
    /// `confirmed`, so nothing is lost.
    append_failed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// To do once the changes they came after are written
    /// ([`SessionHistory::once_written`]), an append having failed.
    once_written: std::sync::Arc<Mutex<Vec<Then>>>,
    /// Updates appended since the last snapshot: one is taken every
    /// [`SNAPSHOT_EVERY`].
    since_snapshot: i64,
    /// The snapshot a large history without one gets as it's first opened,
    /// taken once the song is open ([`first_snapshot`]).
    first_snapshot: first_snapshot::FirstSnapshot,
    /// The light show the song plays, kept in its own file
    /// (`Ignition/<name>.ignition`, `session_text::light_show`); none
    /// when the song's text holds its lighting itself.
    show: Option<String>,
    /// The text files as this session last read or wrote them: otherwise
    /// now, somebody else wrote them since.
    seen: Stamps,
    saved_text: Option<(Vec<u8>, Stamps)>,
    /// What the song came back with that its file doesn't say.
    back: came_back::Back,
    /// Its drive gone, and back.
    back_again: returned::Return,
}

/// The document up to an append to the history file.
#[derive(Clone)]
struct Upto {
    /// Which append: a later one holds everything an earlier one does.
    append: u64,
    /// The document's version there, encoded.
    version: Vec<u8>,
}

/// Something to do once a change is written.
type Then = Box<dyn FnOnce() + Send>;

/// This app's.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Whether version `one` (`26.12.3`) is a later one than `other`.
fn newer(one: &str, other: &str) -> bool {
    let numbers = |version: &str| -> Vec<u64> { version.split(['.', '-', '+']).map_while(|part| part.parse().ok()).collect() };
    numbers(one) > numbers(other)
}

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
    #[error(
        "{path} is in the folder of the song {song:?}, and a folder opens as its one song: open it as its own song, a copy in a folder of its own"
    )]
    InAnotherSongsFolder { path: String, song: String },
    #[error("{path} was changed by a newer version of the app: update this one to change it")]
    TooNew { path: String },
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

/// A file as the disk numbers it: the same through a rename, another for a
/// copy.
type FileId = (u64, u64);

/// `None` for a file that isn't there, and where files have no numbers.
fn file_id(path: &Path) -> Option<FileId> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        fs::metadata(path).ok().map(|found| (found.dev(), found.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

fn file_error(path: &Path) -> impl FnOnce(std::io::Error) -> SessionError + '_ {
    move |why| SessionError::File { path: shown(path), why }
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

/// A folder's name: what a new song's text file is called in it.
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
                which: Mutex::new(Which::of(&inner)),
                switching: Mutex::new(()),
                leaving: Mutex::new(()),
                saving: Mutex::new(()),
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
            which: &self.shared.which,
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
        tracing::debug!(target: "studio::edits", phase = "followers updated", "edit");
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
        tracing::debug!(target: "studio::edits", phase = "followers updated", "edit");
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
        let gone = self.let_go(&key, Folder::is_replaced);
        if self.prepared().contains_key(&key) || self.folder().is_some_and(|open| Self::key(&open) == key) {
            return Ok(());
        }
        let ready = self.read_ready(folder, gone)?;
        self.prepared().entry(key).or_insert(ready);
        Ok(())
    }

    /// The session in `folder` read and made ready, in place of the one
    /// held here that's `gone` from there.
    fn read_ready(&self, folder: &Path, gone: Option<Gone>) -> Result<Prepared, SessionError> {
        let before = self.inner().kept.files.clone();
        let (mut inner, _) = Self::read(folder, None, &before)?;
        gone.into_iter().for_each(|gone| gone.keep_beside(&inner));
        let state = inner.doc.state();
        if let Some(folder) = &mut inner.folder {
            folder.take_first_snapshot();
        }
        Ok(Prepared::new(inner, state))
    }

    /// The song made ready from `key` let go when `is_gone` says so of its
    /// folder: what's there now is what opens, not the copy held here. One
    /// whose edits its disk refused stays, as they're only in it.
    fn let_go(&self, key: &Path, is_gone: impl Fn(&Folder) -> bool) -> Option<Gone> {
        let song = self.prepared().get(key).map(|ready| ready.doc.clone())?;
        let whole = {
            let mut inner = song.inner();
            let Inner { doc, folder, .. } = &mut *inner;
            folder.as_mut().is_some_and(|folder| {
                is_gone(folder) && {
                    folder.store.flush();
                    if folder.opened_again() {
                        folder.keep(doc);
                        folder.store.flush();
                    }
                    is_gone(folder) && folder.store.failed().is_none()
                }
            })
        };
        if !whole {
            return None;
        }
        let ready = self.prepared().remove(key)?;
        tracing::info!(folder = %key.display(), "another song is in this folder now: read again");
        Some(Gone {
            state: ready.state(),
            version: song.inner().doc.version(),
        })
    }

    /// The songs made ready dropped (another setlist opened), but for those
    /// opened to be edited ([`song`](Self::song)) and any whose edits its
    /// disk refused.
    pub fn forget_prepared(&self) {
        self.prepared()
            .retain(|_, prepared| prepared.pinned || prepared.doc.own_trouble() != std::task::Poll::Ready(None));
    }

    /// The song made ready from `folder` dropped, as
    /// [`forget_prepared`](Self::forget_prepared) drops them all.
    pub fn release_prepared(&self, folder: &Path) {
        let key = Self::key(folder);
        let mut prepared = self.prepared();
        if prepared
            .get(&key)
            .is_some_and(|ready| !ready.pinned && ready.doc.own_trouble() == std::task::Poll::Ready(None))
        {
            prepared.remove(&key);
        }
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
        let gone = self.let_go(&key, Folder::is_replaced);
        {
            let ready = self.prepared().get(&key).map(|ready| ready.doc.clone());
            if let Some(song) = ready {
                song.take_in_outside()?;
                if let Some(ready) = self.prepared().get_mut(&key) {
                    ready.pinned = true;
                }
                return Ok(Some(song));
            }
        }
        let reading = self.shared.reading.lock().unwrap_or_else(PoisonError::into_inner);
        // Opened here while this waited for the reading.
        if self.folder().is_some_and(|open| Self::key(&open) == key) {
            return Ok(None);
        }
        // Made ready while this waited: that copy, its history file never
        // open twice.
        if self.prepared().contains_key(&key) {
            drop(reading);
            return self.song(folder);
        }
        let mut ready = self.read_ready(folder, gone)?;
        ready.pinned = true;
        let doc = ready.doc.clone();
        self.prepared().insert(key, ready);
        Ok(Some(doc))
    }

    /// The project of the song in `folder` as it is now, only read: the copy
    /// made ready or being edited where there's one, else its session read
    /// from disk and let go again; and where that is in its history. `None`
    /// when it's the song open here.
    ///
    /// # Errors
    ///
    /// Its session can't be read.
    #[tracing::instrument(skip(self), fields(folder = %folder.display()))]
    pub fn song_state(&self, folder: &Path) -> Result<Option<(ProjectState, SongAt)>, SessionError> {
        let key = Self::key(folder);
        let _reading = self.shared.reading.lock().unwrap_or_else(PoisonError::into_inner);
        let _switching = self.shared.switching.lock().unwrap_or_else(PoisonError::into_inner);
        if self.folder().is_some_and(|open| Self::key(&open) == key) {
            return Ok(None);
        }
        let gone = self.let_go(&key, Folder::is_replaced);
        let prepared = self.prepared().get(&key).map(|ready| ready.doc.clone());
        if let Some(song) = prepared {
            song.take_in_outside()?;
            let inner = song.inner();
            return Ok(Some((inner.doc.state(), inner.at())));
        }
        drop(_switching);
        let ready = self.read_ready(folder, gone)?;
        let at = ready.doc.at();
        Ok(Some((ready.state, at)))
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
    fn read_once(folder: &Path, asked: Option<&Path>, before: &project_file::ProjectFile) -> Result<(Inner, Opened), SessionError> {
        if !folder.join(HISTORY).exists() && old_studio(folder) {
            return Err(SessionError::OldStudio { path: shown(folder) });
        }
        // Not what it's in: without that its drive is gone, and the song isn't a new one.
        if !folder.is_dir() {
            fs::create_dir(folder).map_err(file_error(folder))?;
        }
        let history = folder.join(HISTORY);
        let had_history = history.exists();
        // A refused first open must leave no database claiming this song.
        if !had_history {
            let file = asked.map_or_else(|| song_file(folder), Path::to_path_buf);
            if let (_, Some(disk)) = OnDisk::read(folder, &file)? {
                disk.check_text(folder, &file)?;
            }
        }
        let store = Store::open(&history).map_err(history_error(&history))?;
        // A peer of its own for each opening: what the history already
        // holds is then another peer's, never a step this copy's undo takes back.
        let mut recovered = false;
        let mut first_snapshot = None;
        let mut doc = if had_history {
            let stored = store.load().map_err(history_error(&history))?;
            // A large imported song can stay below the periodic snapshot
            // interval for years. Give it one, once, keeping every update.
            let cache = stored.snapshot.is_none()
                && stored.updates.iter().map(Vec::len).sum::<usize>() >= 1 << 20
                && store.saved_by().is_ok_and(|by| !by.is_some_and(|v| newer(&v, VERSION)));
            let warm = stored.snapshot.is_some() && store.saved_by().is_ok_and(|by| !by.is_some_and(|v| newer(&v, VERSION)));
            let all = stored.all();
            match LoroProject::restore(fresh_peer(), &all) {
                Ok(doc) => {
                    if warm {
                        read_cache::warm(folder, &doc, &all);
                    }
                    first_snapshot = cache.then_some(all);
                    doc
                }
                Err(why) => {
                    let Some(good) = recovery::last_good(&store, &history, &all)? else {
                        return Err(SessionError::NotAHistory {
                            path: shown(&history),
                            why: why.to_string(),
                        });
                    };
                    recovered = true;
                    good
                }
            }
        } else {
            LoroProject::new(fresh_peer())
        };
        if doc.newer().is_some_and(|newer| !newer.is_readable) {
            return Err(SessionError::TooNew { path: shown(folder) });
        }
        let since_snapshot = store
            .last_update()
            .and_then(|last| Ok(last - store.last_snapshot()?))
            .map_err(history_error(&history))?;
        let mut folder = Folder::new(folder, store, doc.version(), since_snapshot);
        if let Some(updates) = first_snapshot {
            // On its way: an edit doesn't take one of its own in its place.
            folder.since_snapshot = 0;
            folder.first_snapshot = first_snapshot::FirstSnapshot::Due(updates);
        }
        folder.settle_file(asked, had_history)?;
        folder.recall(&doc).map_err(history_error(&history))?;
        let opened = folder.read_song(&mut doc, had_history)?;
        if recovered {
            folder.recovered(format!(
                "Recovered {} from readable history edits. Damaged data was kept.",
                folder.name
            ));
        }
        if doc.holds_another() {
            tracing::warn!("the song opened has another song mixed into its history");
            folder.recovered(format!(
                "{ANOTHER_SONG_IN_IT} {}: its history holds two that began apart. Nothing was changed. Until it has been sorted out, work on a copy.",
                folder.name
            ));
        }
        let was_clean = folder.is_clean(&doc);
        disk::local_media(&mut doc, &mut folder)?;
        if was_clean {
            folder.still_clean(&doc);
        }
        folder.resume_pending(&mut doc);
        folder.recalled(&doc).map_err(history_error(&history))?;
        let kept = kept::Kept::load(&folder, doc.version(), before).map_err(history_error(&history))?;
        let mut inner = Inner {
            fresh: doc.version().len() <= 1,
            doc,
            id: fresh_document(),
            folder: Some(folder),
            kept,
        };
        inner.keep_found();
        Ok((inner, opened))
    }

    /// Seed a window before it joins the session, under the same lock
    /// as edits so the fork and its cached read agree.
    pub fn for_window(&self, peer: u64) -> Option<LoroProject> {
        self.inner().doc.for_window(peer)
    }

    /// Where the song is in its history.
    pub fn at(&self) -> SongAt {
        self.inner().at()
    }

    /// The project as it is now.
    pub fn state(&self) -> ProjectState {
        self.inner().doc.state()
    }

    /// Check the song's identity before creating new media in its folder.
    /// An untitled project can still record in its temporary location.
    ///
    /// # Errors
    /// The folder changed or the original drive is no longer mounted.
    pub fn check_media_folder(&self, path: &Path) -> Result<(), SessionError> {
        let history = path.join(HISTORY);
        let opened = {
            let inner = self.inner();
            let Some(folder) = &inner.folder else { return Ok(()) };
            if folder.path != path {
                return Err(file_error(path)(std::io::Error::other("the open song changed")));
            }
            folder.file
        };
        Folder::check_drive(&history, opened).map_err(history_error(&history))
    }

    /// Shared history gained since a sync version, separate from personal Undo.
    pub fn steps_since(&self, version: &sync::Version) -> Result<Vec<loro_project::DocumentStep>, loro_project::NotAVersion> {
        self.inner().doc.steps_since(&version.0)
    }

    /// The song as it was at `version`, or none when its history no longer
    /// goes back there.
    #[must_use]
    pub fn state_at(&self, version: &sync::Version) -> Option<ProjectState> {
        self.inner().doc.state_at(&version.0)
    }

    pub fn limit_undo(&self, steps: usize) {
        self.inner().doc.limit_undo(steps);
    }

    /// This computer's folder for what was worked out of songs' files, with
    /// a song open: read again or measured again when it's gone.
    pub fn reads_folder(&self) -> Option<PathBuf> {
        if self.opens() == 0 {
            return None;
        }
        read_cache::location(&self.folder()?)?.parent().map(Path::to_owned)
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

    /// Which document is open, never waiting for whoever is changing it:
    /// how many times another has taken the open one's place (a song
    /// opened, the same folder read again; not a first save), and the
    /// document's id, `None` for a blank one: nothing done in it yet, so
    /// it's anyone's.
    pub fn which(&self) -> (u64, Option<u64>) {
        let which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
        let is_named = !which.joining && (which.theirs || !which.blank);
        (which.replaced, is_named.then_some(which.id))
    }

    /// Take in `updates` of `document`: the open one's, a song's kept ready,
    /// or one let go since, read from its folder and put back. A blank
    /// session becomes that document's copy. `false` when it isn't here.
    /// Which it is, is looked at as they're taken in: a switch meanwhile
    /// never puts one song's edits in another.
    ///
    /// # Errors
    ///
    /// One that isn't an update; the others were taken in.
    pub fn receive_of(&self, document: u64, updates: Vec<Update>) -> Result<bool, SyncError> {
        let mut updates = Some(updates);
        // Theirs, joined before it had its name: it has it now, and is let
        // go of as they open another.
        let here = |inner: &Inner| inner.id == document;
        let mut taken = self.taken_where(document, &here, &mut updates);
        if taken.is_none() {
            // Not in either place: perhaps just changing places. Nothing
            // does while this is held.
            let _switching = self.shared.switching.lock().unwrap_or_else(PoisonError::into_inner);
            taken = self.taken_where(document, &here, &mut updates);
        }
        if let Some((session, taken)) = taken {
            if Arc::ptr_eq(&session.shared, &self.shared) {
                self.named_as_joined(document);
            }
            // Told with nothing held.
            session.changed();
            return taken.map(|()| true);
        }
        let left = {
            let which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
            which
                .left
                .iter()
                .rev()
                .find(|left| left.id == document)
                .map(|left| left.folder.clone())
        };
        match left {
            Some(Some(folder)) => self.receive_left(document, &folder, updates),
            // Never saved: it went with its last edit.
            Some(None) => Ok(false),
            None => {
                let mut inner = self.inner();
                let (named, joining) = {
                    let which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
                    (which.theirs || !which.blank, which.joining)
                };
                if !joining && (named || !inner.is_blank()) {
                    return Ok(false);
                }
                inner.id = document;
                self.theirs_now(document);
                let taken = inner.take_in(updates.take().unwrap_or_default());
                drop(inner);
                self.changed();
                taken.map(|()| true)
            }
        }
    }

    /// The document open is a copy of `document`, somebody else's: named so,
    /// not another in its place.
    fn theirs_now(&self, document: u64) {
        let mut which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
        which.id = document;
        which.theirs = true;
        which.joining = false;
    }

    /// What's open, if it was joining somebody else's session, is theirs and
    /// of `document`, some of which has come.
    fn named_as_joined(&self, document: u64) {
        let inner = self.inner();
        let is_joining = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner).joining;
        if is_joining && inner.id == document && !inner.is_blank() {
            self.theirs_now(document);
        }
    }

    /// What others' changes to `inner`, the open one, are held to. None for
    /// a copy of what somebody else shares: they say what's in it.
    fn held_to(&self, inner: &Inner) -> Option<(Begun, usize)> {
        let which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
        if which.theirs || which.joining {
            return None;
        }
        drop(which);
        // Others' first steps in one just begun, never a whole song: whoever
        // sends them was looked at closer as they came in.
        let most = if inner.fresh { loro_project::A_SONG } else { 1 };
        // An empty one has nothing it could be mixed with.
        let begun = inner.doc.begun();
        (!begun.is_empty()).then(|| (begun.letting_in(&self.let_in(inner.id)), most))
    }

    /// Whose beginnings are `document`'s, as they were looked at.
    fn let_in(&self, document: u64) -> std::collections::BTreeSet<u64> {
        let which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
        let of = which.let_in.iter().find(|(id, _)| *id == document);
        of.map(|(_, authors)| authors.clone()).unwrap_or_default()
    }

    /// The windows here take new copies of what's open, though it's the same
    /// one: something reached theirs that isn't of it.
    pub fn seen_afresh(&self) {
        let _inner = self.inner();
        self.shared.which.lock().unwrap_or_else(PoisonError::into_inner).replaced += 1;
    }

    /// Whether what's open is a copy of what somebody else shares, kept by
    /// them and not here.
    pub fn is_a_copy(&self) -> bool {
        let inner = self.inner();
        let which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
        inner.folder.is_none() && (which.theirs || which.joining)
    }

    /// Our copy of somebody else's session emptied, to be filled by them
    /// again. Never one that's ours ([`is_a_copy`](Self::is_a_copy)), nor one
    /// that has more by now than it had at `kept`.
    pub fn begin_again(&self, kept: &Version) -> bool {
        if !self.is_a_copy() {
            return false;
        }
        let last = {
            let mut inner = self.inner();
            if !inner.doc.is_at(&kept.0) {
                return false;
            }
            let mut empty = Inner::empty(fresh_peer());
            empty.id = inner.id;
            let last = std::mem::replace(&mut *inner, empty);
            let mut which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
            which.replaced += 1;
            (which.blank, which.theirs, which.joining) = (true, true, false);
            last
        };
        self.changed();
        drop(last);
        true
    }

    /// What `update` begins rather than changes, of the document open. Of
    /// one let go since, which isn't read for it, whatever `update` has from
    /// its author's first step on. None when `document` is neither.
    pub fn begins_in(&self, document: u64, update: &Update) -> Option<Beginning> {
        let open = {
            let inner = self.inner();
            (inner.id == document).then(|| inner.doc.begun())
        };
        let is_left = || {
            let which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
            which.left.iter().any(|left| left.id == document)
        };
        let begun = open.or_else(|| is_left().then(Begun::default))?;
        Some(begun.letting_in(&self.let_in(document)).begins(&update.0))
    }

    /// Whether nothing was in `document`, the one open or one let go, as it
    /// was opened.
    pub fn is_new(&self, document: u64) -> bool {
        let which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
        if which.id == document {
            which.fresh
        } else {
            which.left.iter().any(|left| left.id == document && left.fresh)
        }
    }

    /// The folder of `document`, one let go: none when it's the one open, or
    /// isn't known, or never had any.
    pub fn left_in(&self, document: u64) -> Option<PathBuf> {
        let which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
        let left = which.left.iter().rev().find(|left| left.id == document);
        left.filter(|_| which.id != document)?.folder.clone()
    }

    /// Who does what's done in what's open itself: another for each song.
    pub fn author(&self) -> u64 {
        self.inner().doc.author()
    }

    /// What `authors` began is `document`'s, the one open or one let go.
    pub fn lets_in(&self, document: u64, authors: &[u64]) {
        let mut which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, there)) = which.let_in.iter_mut().find(|(id, _)| *id == document) {
            there.extend(authors);
            return;
        }
        if which.let_in.len() > LEFT_KEPT {
            which.let_in.pop_front();
        }
        which.let_in.push_back((document, authors.iter().copied().collect()));
    }

    /// What's open holds at this moment, by who did it: it stays that when
    /// the song goes on.
    pub fn contents(&self) -> Contents {
        self.inner().doc.begun()
    }

    /// The authors who did more in `update` than what's open has of them.
    pub fn lacks(&self, update: &Update) -> Vec<u64> {
        let begun = self.inner().doc.begun();
        begun.lacks(&update.0)
    }

    /// Whether what's open has all of a copy of `document` at `version`; none
    /// when that isn't the one open.
    pub fn has_of(&self, document: u64, version: &Version) -> Option<bool> {
        let inner = self.inner();
        (inner.id == document).then(|| version.0.is_empty() || inner.doc.includes(&version.0))
    }

    /// Whether what's open has all that `author` had done in a copy at
    /// `version`.
    pub fn has_all_by(&self, author: u64, version: &Version) -> bool {
        version.0.is_empty() || self.inner().doc.includes_of(author, &version.0)
    }

    /// The session is shared from here: it has its name from now on, with
    /// nothing in it yet too, for whoever joins.
    pub fn is_shared(&self) {
        // Held: not while another takes its place. So below.
        let _inner = self.inner();
        let mut which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
        (which.blank, which.shared) = (false, true);
    }

    /// Somebody else's session is joined: a blank one here becomes a copy
    /// of it, with what's done until it's heard of; one with something in
    /// it and no folder is let go of for it when it `goes`, and stays
    /// otherwise ([`follow`](Self::follow)). A copy of theirs still empty
    /// keeps its name: it's no blank one, whoever comes and goes meanwhile.
    /// Said again as they come, it's as it was, whatever they've sent by then.
    pub fn joins(&self, goes: bool) {
        let inner = self.inner();
        let mut which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
        which.shared = false;
        if inner.folder.is_none() && !(which.theirs && inner.is_blank()) {
            which.joining = inner.is_blank() || (which.joining && !goes);
            which.theirs = (which.theirs || goes) && !which.joining;
        }
    }

    /// What's open is ours: it stays until it's kept somewhere.
    pub fn is_ours(&self) {
        let _inner = self.inner();
        let mut which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
        (which.theirs, which.joining, which.shared) = (false, false, false);
    }

    /// `updates` of `document` taken in by the open session or the song made
    /// ready that `is` says, whichever it is; left as they were when neither
    /// is.
    fn taken_where(
        &self,
        document: u64,
        is: &dyn Fn(&Inner) -> bool,
        updates: &mut Option<Vec<Update>>,
    ) -> Option<(SessionHistory, Result<(), SyncError>)> {
        // Copied out first: a song being saved is waited for with the songs
        // made ready free to be asked for.
        let songs: Vec<SessionHistory> = self.prepared().values().map(|song| song.doc.clone()).collect();
        std::iter::once(self.clone()).chain(songs).find_map(|session| {
            let begun = {
                let inner = session.inner();
                if !is(&inner) {
                    return None;
                }
                if inner.id == document && Arc::ptr_eq(&session.shared, &self.shared) {
                    session.held_to(&inner)
                } else {
                    Some(self.held_as_left(document, &inner))
                }
            };
            // With nothing held: a large one takes a moment to look at.
            let sifted = updates.as_mut().map_or(Ok(()), |updates| sift(begun.as_ref(), updates));
            let taken = {
                let mut inner = session.inner();
                if !is(&inner) {
                    return None;
                }
                inner.take_in(updates.take()?)
            };
            Some((session, sifted.and(taken)))
        })
    }

    /// What others' changes to `inner`, let go as `document`, are held to:
    /// only what was looked at begins in it, with nothing in it too.
    fn held_as_left(&self, document: u64, inner: &Inner) -> (Begun, usize) {
        (inner.doc.begun().letting_in(&self.let_in(document)), 1)
    }

    /// `updates` of `document`, a song let go since, put in the one in
    /// `folder`: open again by now, made ready, or read from disk for this
    /// alone.
    fn receive_left(&self, document: u64, folder: &Path, mut updates: Option<Vec<Update>>) -> Result<bool, SyncError> {
        let key = Self::key(folder);
        let reading = self.shared.reading.lock().unwrap_or_else(PoisonError::into_inner);
        let same = |inner: &Inner| inner.folder.as_ref().is_some_and(|open| Self::key(&open.path) == key);
        let taken = {
            let _switching = self.shared.switching.lock().unwrap_or_else(PoisonError::into_inner);
            self.taken_where(document, &same, &mut updates)
        };
        if let Some((session, taken)) = taken {
            drop(reading);
            session.changed();
            return taken.map(|()| true);
        }
        // Reading makes a folder that isn't there: one deleted stays so.
        if !folder.join(HISTORY).exists() {
            return Ok(false);
        }
        let _leaving = self.shared.leaving.lock().unwrap_or_else(PoisonError::into_inner);
        match self.read_ready(folder, None) {
            // Written to its history as it's let go.
            Ok(song) => {
                let mut updates = updates.unwrap_or_default();
                let mut inner = song.doc.inner();
                let sifted = sift(Some(&self.held_as_left(document, &inner)), &mut updates);
                sifted.and(inner.take_in(updates)).map(|()| true)
            }
            Err(why) => {
                tracing::warn!(%why, folder = %folder.display(), "an edit came for a song that was closed, and it couldn't be read");
                Ok(false)
            }
        }
    }

    /// Become a copy of `document`, the song a session joined from
    /// elsewhere has open now: what's open here is let go (a song in a
    /// folder is kept there whole) and an empty copy, which they fill, takes
    /// its place. `false`, and nothing changed, when what's open is ours and
    /// was never saved: it would be gone; or while a song is being opened.
    pub fn follow(&self, document: u64) -> bool {
        // A song being read or let go of now: asked again soon. Held till
        // this one is whole, so it's never read before that.
        let _reading = match self.shared.reading.try_lock() {
            Ok(reading) => reading,
            Err(TryLockError::Poisoned(reading)) => reading.into_inner(),
            Err(TryLockError::WouldBlock) => return false,
        };
        let mut empty = Inner::empty(fresh_peer());
        empty.id = document;
        let leaving = self.shared.leaving.lock().unwrap_or_else(PoisonError::into_inner);
        let outgoing = {
            let mut inner = self.inner();
            if inner.id == document {
                return true;
            }
            let (theirs, joining) = {
                let which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
                (which.theirs, which.joining && inner.folder.is_none())
            };
            if joining || (!theirs && inner.is_blank()) {
                // Nothing to let go: this one is theirs from now on.
                inner.id = document;
                self.theirs_now(document);
                return true;
            }
            if inner.folder.is_none() && !theirs {
                return false;
            }
            std::mem::replace(&mut *inner, empty)
        };
        {
            let mut which = self.shared.which.lock().unwrap_or_else(PoisonError::into_inner);
            which.theirs = which.id == document;
        }
        // Its writes finished with nothing locked.
        self.hold_unwritten(outgoing);
        drop(leaving);
        self.changed();
        true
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
        inner.folder.as_ref().map(|folder| (inner.id, name_of(&folder.path)))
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
        if !session_text::light_show::is_name(name) {
            return Err(SessionError::ShowName { name: name.to_owned() });
        }
        // The show it played keeps what was changed in it. One whose file
        // isn't here (not synced yet) isn't made anew without its lighting.
        let is_here = self
            .inner()
            .folder
            .as_ref()
            .is_none_or(|folder| folder.show_file().is_none_or(|show| show.exists()));
        if is_here {
            self.save()?;
        }
        let count = {
            let mut inner = self.inner();
            {
                let Inner { doc, folder, .. } = &mut *inner;
                folder
                    .as_mut()
                    .ok_or(SessionError::NoFolder)?
                    .take_in_changed(doc, Drive::Required)?;
            }
            let folder = inner.folder.as_ref().ok_or(SessionError::NoFolder)?;
            let show_file = session_text::light_show::file(&folder.path, name);
            let state = inner.doc.state();
            let as_read = stamp(&show_file);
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
            // Written since it was read just now, it's somebody else's change.
            folder.seen.show = as_read;
            actions.len()
        };
        self.changed();
        self.save()?;
        Ok(count)
    }

    /// Run actions as one step, kept in the history as it happens.
    pub fn execute_all(&self, actions: &[ProjectAction]) -> Result<(), ProjectError> {
        self.inner().run(actions)?;
        self.changed();
        Ok(())
    }

    /// Keep an edit read from a running instance only in the song that
    /// was open when the read began. A switch and the write share the lock.
    pub fn execute_in(&self, document: u64, actions: &[ProjectAction]) -> Result<(), ProjectError> {
        {
            let mut inner = self.inner();
            if inner.id != document {
                return Ok(());
            }
            inner.run(actions)?;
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

    /// Run what `make` makes of the project as it is, kept in the history
    /// but no step of anyone's: undo leaves it be. Nobody's edit comes
    /// between the two, to be written back over.
    pub fn mend(&self, make: impl FnOnce(&ProjectState) -> Vec<ProjectAction>) -> Result<(), ProjectError> {
        {
            let mut inner = self.inner();
            let actions = make(&inner.doc.state());
            if actions.is_empty() {
                return Ok(());
            }
            let was_clean = inner.is_clean();
            inner.doc.mend(&actions)?;
            inner.keep();
            inner.still_clean(was_clean);
        }
        self.changed();
        Ok(())
    }

    /// Make a new session in `folder` (made if it isn't there) and open it.
    /// Refused if the folder holds a session already.
    #[tracing::instrument(skip(self), fields(folder = %folder.display()))]
    pub fn create(&self, folder: &Path) -> Result<Opened, SessionError> {
        if folder.join(HISTORY).exists() || song_file(folder).exists() {
            return Err(SessionError::AlreadyASession { path: shown(folder) });
        }
        fs::create_dir_all(folder).map_err(file_error(folder))?;
        // One held here from a folder of this name is of one renamed or
        // deleted since: there's no song in this.
        let key = Self::key(folder);
        self.let_go(&key, |_| true);
        if self.prepared().contains_key(&key) {
            return Err(SessionError::AlreadyASession { path: shown(folder) });
        }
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
    ///
    /// `path` is the folder, or the song's text in it: that one is then the
    /// song's file, or it's refused ([`refuse_in_another_songs_folder`]).
    pub fn open(&self, path: &Path) -> Result<Opened, SessionError> {
        self.open_with(path)
    }

    /// A set may play a prepared song with its drive away. A changed
    /// file on a connected drive must still read before it plays.
    pub fn open_in_a_set(&self, folder: &Path) -> Result<Opened, SessionError> {
        self.open(folder)
    }

    #[tracing::instrument(name = "open", skip(self), fields(folder = %path.display()))]
    fn open_with(&self, path: &Path) -> Result<Opened, SessionError> {
        refuse_in_another_songs_folder(path)?;
        let (folder, asked) = own_file::of_path(path);
        let key = Self::key(folder);
        let gone = self.let_go(&key, Folder::is_replaced);
        // Ready: what somebody else wrote in its text since comes in first,
        // or it stays ready as it is.
        let beside = self.prepared().get(&key).map(|ready| ready.doc.clone());
        let taken = beside.map_or(Ok(None), |song| song.take_in_outside())?;
        let switching = self.shared.switching.lock().unwrap_or_else(PoisonError::into_inner);
        let ready = self.prepared().remove(&key);
        if let Some(ready) = ready {
            let state = ready.state();
            let mut inner = ready.doc.take_inner();
            if let Inner {
                doc, folder: Some(folder), ..
            } = &mut inner
            {
                folder.look_again(doc);
            }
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
            drop(switching);
            self.shared.opens.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.tell_state(&state);
            return Ok(taken.map_or(Opened::History, |actions| Opened::HistoryAndText { actions }));
        }
        drop(switching);
        let reading = self.shared.reading.lock().unwrap_or_else(PoisonError::into_inner);
        // Made ready while this waited for the reading: swapped in after all.
        if self.prepared().contains_key(&key) {
            drop(reading);
            return self.open_with(path);
        }
        // The song open, when it's this folder's: as it was before it's
        // written, so all of this is in the file read below.
        let (before, open_here) = {
            let inner = self.inner();
            let is_here = inner.folder.as_ref().is_some_and(|open| Self::key(&open.path) == key);
            (inner.kept.files.clone(), is_here.then(|| inner.doc.version()))
        };
        if open_here.is_some() {
            // What's open written whole first: reopening the same folder reads
            // its history file from a second handle, which a write still on
            // the writer's thread would hold locked.
            self.write_all();
            // Read again over edits the disk refused, they'd be gone.
            if let Some(open) = &self.inner().folder
                && Self::key(&open.path) == key
            {
                open.check()?;
            }
        } else {
            // Written while the other is read, and waited for as it's left.
            self.inner().keep();
        }
        let (inner, opened) = Self::read(folder, asked, &before)?;
        gone.into_iter().for_each(|gone| gone.keep_beside(&inner));
        let leaving = self.shared.leaving.lock().unwrap_or_else(PoisonError::into_inner);
        let (outgoing, is_here) = {
            let mut current = self.inner();
            let outgoing = std::mem::replace(&mut *current, inner);
            // The same song read again: what was done in it while it was
            // read is in the copy going out, so it's taken in from there. A
            // folder that lacks what was written has another song in it (an
            // older copy put back, a new one by the same name), which the
            // one going out is no part of.
            let is_here = outgoing.folder.as_ref().is_some_and(|open| Self::key(&open.path) == key);
            let reopened = is_here && open_here.is_some_and(|whole| current.doc.includes(&whole));
            if is_here && !reopened {
                let gone = Gone {
                    state: outgoing.doc.state(),
                    version: outgoing.doc.version(),
                };
                gone.keep_beside(&current);
            }
            if reopened {
                let late = outgoing.doc.missing_from(&current.doc.version());
                if current.doc.receive(&[late]).is_err() {
                    tracing::warn!("what was done while the song was read again couldn't be taken in");
                }
            }
            (outgoing, is_here)
        };
        // Its writes finished with nothing locked.
        if is_here {
            // And its history file let go of, before this one's writes to it.
            // Nothing is in it alone: that was taken in, or kept beside.
            drop(outgoing);
            self.inner().keep();
        } else {
            self.hold_unwritten(outgoing);
            self.let_go_by_old_name();
        }
        drop(leaving);
        drop(reading);
        self.shared.opens.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.changed();
        // Only opening asks for it, so it waits till the song is there.
        if let Some(folder) = &mut self.inner().folder {
            folder.take_first_snapshot();
        }
        Ok(opened)
    }

    /// `then`, on the writer's thread, once the history file holds every
    /// change made so far, however long that takes (a full disk): never
    /// waited for here. Not at all if the session closes before, or has no
    /// folder.
    pub fn once_written(&self, then: impl FnOnce() + Send + 'static) {
        let mut inner = self.inner();
        inner.keep();
        let Some(folder) = &inner.folder else { return };
        let (upto, confirmed, waiting) = (folder.kept.append, folder.confirmed.clone(), folder.once_written.clone());
        let away = folder.away.clone();
        folder.store.after(move || {
            // Asked of the file, not of whether an append failed: a retry
            // queued since isn't written yet.
            if !away.load(std::sync::atomic::Ordering::Acquire) && confirmed.lock().unwrap_or_else(PoisonError::into_inner).append >= upto {
                then();
            } else {
                waiting.lock().unwrap_or_else(PoisonError::into_inner).push(Box::new(then));
            }
        });
    }

    /// Leave what's open for an empty document of its own with no folder:
    /// the song it was is whole in its folder, or kept here till it is.
    pub fn blank(&self) {
        let mut blank = Inner::empty(fresh_peer());
        blank.kept.reopened(&self.inner().kept.files);
        self.leave_for(blank);
        self.shared.opens.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.changed();
    }

    /// `next`, with no folder, in place of what's open: the song it was is
    /// whole in its folder, or kept here till it is.
    fn leave_for(&self, next: Inner) {
        // An edit on its way to it waits till it's whole, then finds it there.
        let _reading = self.shared.reading.lock().unwrap_or_else(PoisonError::into_inner);
        self.write_all();
        let _leaving = self.shared.leaving.lock().unwrap_or_else(PoisonError::into_inner);
        let outgoing = std::mem::replace(&mut *self.inner(), next);
        // Its writes finished with nothing locked.
        self.hold_unwritten(outgoing);
    }

    /// Every song edited here whole on disk: the one open, those kept ready
    /// beside it, and one that's being left for another, waited for.
    pub fn finish(&self) {
        // Nothing changes place while these are held: each is in one of them.
        let _switching = self.shared.switching.lock().unwrap_or_else(PoisonError::into_inner);
        let _leaving = self.shared.leaving.lock().unwrap_or_else(PoisonError::into_inner);
        let beside: Vec<SessionHistory> = self.prepared().values().map(|song| song.doc.clone()).collect();
        for song in std::iter::once(self).chain(&beside) {
            song.write_all();
        }
    }

    /// Everything the history file lacks written, what a write before was
    /// refused included, and waited for.
    fn write_all(&self) {
        let mut inner = self.inner();
        let Inner { doc, folder, .. } = &mut *inner;
        if let Some(folder) = folder {
            folder.write_all(doc);
        }
    }

    /// A song just left, let go once it's whole in its place on disk. One
    /// that isn't (a full disk, its drive gone) is kept beside the song open,
    /// as one being edited: its edits are only here, and they're written when
    /// they can be ([`trouble`](Self::trouble)). With `leaving` held.
    fn hold_unwritten(&self, mut left: Inner) {
        let Inner {
            doc, folder: Some(folder), ..
        } = &mut left
        else {
            return;
        };
        folder.write_all(doc);
        if folder.is_whole(doc) {
            return;
        }
        let key = Self::key(&folder.path);
        tracing::warn!(folder = %key.display(), "a song left with edits that aren't in its place on disk: kept until they are");
        let state = left.doc.state();
        let mut ready = Prepared::new(left, state);
        ready.pinned = true;
        self.prepared().insert(key, ready);
    }

    /// The song open now, kept here too by the name its folder had before
    /// ([`hold_unwritten`](Self::hold_unwritten)), let go by that one: what
    /// was done in it is in the file it's open from.
    fn let_go_by_old_name(&self) {
        let Some(open) = self.inner().folder.as_ref().and_then(|folder| folder.file) else {
            return;
        };
        self.prepared().retain(|_, song| {
            let song = song.doc.inner();
            let is_it = |folder: &Folder| folder.file == Some(open) && folder.is_written(&song.doc);
            !song.folder.as_ref().is_some_and(is_it)
        });
    }

    /// Why the changes of the song open, or of one kept beside it, aren't
    /// being written to its history file (a full disk), or none when they
    /// are. What isn't written is tried again, so asking now and then writes
    /// it once it can be. `Pending` while the session is being changed:
    /// never waited for.
    pub fn trouble(&self) -> std::task::Poll<Option<String>> {
        use std::task::Poll;
        let Poll::Ready(open) = self.own_trouble() else {
            return Poll::Pending;
        };
        let beside: Vec<SessionHistory> = {
            let Ok(prepared) = self.shared.prepared.try_lock() else {
                return Poll::Pending;
            };
            prepared.values().map(|song| song.doc.clone()).collect()
        };
        // Every one asked, so every one is tried again.
        let beside: Vec<String> = beside
            .iter()
            .filter_map(|song| match song.own_trouble() {
                Poll::Ready(Some(why)) => Some(format!(
                    "{}: {why}",
                    song.folder().map(|folder| name_of(&folder)).unwrap_or_default()
                )),
                _ => None,
            })
            .collect();
        Poll::Ready(open.or_else(|| beside.into_iter().next()))
    }

    /// Age of the oldest history write, including one already on the drive.
    /// A status sample skips a busy document.
    pub fn saving_for(&self) -> Option<std::time::Duration> {
        if self.shared.saving.try_lock().is_err() {
            return Some(std::time::Duration::ZERO);
        }
        self.shared.inner.try_lock().ok()?.folder.as_ref()?.waiting.age()
    }

    /// Whether the open song has all of what a copy of it at `version` had.
    /// `Pending` while the session is being changed (ask again): this never
    /// waits.
    pub fn has(&self, version: &Version) -> std::task::Poll<bool> {
        self.shared.inner.try_lock().map_or(std::task::Poll::Pending, |inner| {
            std::task::Poll::Ready(inner.doc.includes(&version.0))
        })
    }

    /// Whether the song has just what a copy of it at `version` has, in
    /// whatever order that copy wrote it. `Pending` while it's being
    /// changed; never waits.
    pub fn is_at(&self, version: &Version) -> std::task::Poll<bool> {
        self.shared.inner.try_lock().map_or(std::task::Poll::Pending, |inner| {
            std::task::Poll::Ready(inner.doc.is_at(&version.0))
        })
    }

    /// [`trouble`](Self::trouble) of this one song.
    fn own_trouble(&self) -> std::task::Poll<Option<String>> {
        let Ok(mut inner) = self.shared.inner.try_lock() else {
            return std::task::Poll::Pending;
        };
        if let Some(folder) = &mut inner.folder
            && folder.opened_again()
        {
            self.shared.which.lock().unwrap_or_else(PoisonError::into_inner).file = folder.file;
            // What it lacks.
            inner.keep();
        }
        let why = inner.folder.as_ref().and_then(|folder| {
            folder.store.queue_aside();
            folder.store.failed()
        });
        if why.is_some() {
            inner.keep();
        }
        if let Some(folder) = &inner.folder
            && (why.is_some() || folder.away.load(std::sync::atomic::Ordering::Acquire))
        {
            folder.look_for_the_file(inner.doc.version(), why.is_some());
        }
        if why.is_none()
            && let Some(folder) = &inner.folder
            && folder.away.load(std::sync::atomic::Ordering::Acquire)
        {
            let path = folder.path.join(HISTORY);
            let opened = folder.file;
            let away = folder.away.clone();
            let waiting = folder.once_written.clone();
            let confirmed = folder.confirmed.clone();
            let upto = folder.kept.append;
            folder.store.after(move || {
                if confirmed.lock().unwrap_or_else(PoisonError::into_inner).append >= upto
                    && Folder::check_drive(&path, opened).is_ok()
                    && away.swap(false, std::sync::atomic::Ordering::AcqRel)
                {
                    for then in std::mem::take(&mut *waiting.lock().unwrap_or_else(PoisonError::into_inner)) {
                        then();
                    }
                }
            });
            return std::task::Poll::Ready(Some(format!(
                "{} is missing or replaced. Reconnect the original drive or save a copy.",
                folder.path.display()
            )));
        }
        std::task::Poll::Ready(why)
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

    /// Write the project as text to the song's file ([`song_file`]: the one
    /// it was opened from, else `<folder>/<name>.session`), and note in
    /// the history which update it was written at. Gives the file.
    ///
    /// No snapshot: a save adds nothing to the document, and the history
    /// already holds every update. Opening reads the newest snapshot (one
    /// every [`SNAPSHOT_EVERY`] updates) and at most that many updates after
    /// it, saved or not; a snapshot on every save made an agent saving
    /// after each placement keep the whole song again each time (half of
    /// an 84 MB history for a 570 KB song).
    ///
    /// A text somebody else wrote since it was read here is taken in first
    /// ([`disk::take_in`]), as opening would, never written over; one that
    /// doesn't read stays in place and the save is refused.
    #[tracing::instrument(skip(self))]
    pub fn save(&self) -> Result<PathBuf, SessionError> {
        let _saving = self.shared.saving.lock().unwrap_or_else(PoisonError::into_inner);
        let mut inner = self.inner();
        let id = inner.id;
        // Its text would lack what this build can't name: the song a newer
        // one saved stays as it is.
        if inner.doc.newer().is_some() {
            let folder = inner.folder.as_ref().ok_or(SessionError::NoFolder)?;
            return Err(SessionError::TooNew { path: shown(&folder.path) });
        }
        inner.folder.as_mut().ok_or(SessionError::NoFolder)?.keep_older()?;
        let folder = inner.folder.as_ref().expect("open folder");
        let file = folder.text_file();
        if folder.show.is_none() {
            let version = inner.doc.version();
            let unchanged = folder
                .saved_text
                .as_ref()
                .is_some_and(|(saved, stamps)| *saved == version && *stamps == folder.seen);
            let state = (!unchanged).then(|| inner.doc.state());
            inner.keep();
            let folder = inner.folder.as_mut().expect("open folder");
            if state.is_some() {
                folder.being_written();
            }
            let result = folder.queue_save(state.clone());
            drop(inner);
            let stamp = result.recv().map_err(|_| SessionError::File {
                path: shown(&file),
                why: std::io::Error::other("history writer stopped during save"),
            })??;
            inner = self.inner();
            if inner.id != id || inner.folder.as_ref().is_none_or(|folder| folder.text_file() != file) {
                return Err(SessionError::File {
                    path: shown(&file),
                    why: std::io::Error::other("the open song changed during save"),
                });
            }
            if let Some(stamp) = stamp {
                let folder = inner.folder.as_mut().expect("same open folder");
                folder.seen.song = stamp;
                folder.now_saved(version.clone(), state);
                folder.saved_text = Some((version, folder.seen));
                folder.put_beside_away();
                self.shared.saves.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                return Ok(file);
            }
        }
        // An outside edit must be imported before writing, and a separate
        // light show coordinated with the song as a pair.
        let before = inner.doc.version();
        let saved = inner.save();
        let taken = inner.doc.version() != before;
        drop(inner);
        drop(_saving);
        if saved.is_ok() {
            self.shared.saves.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        // What somebody else wrote came in: saved or not, the project has it.
        if taken {
            self.changed();
        }
        saved
    }

    /// What somebody else wrote in this song's text since it was read or
    /// written here, taken in: how many actions it took, none when nobody
    /// did. One that doesn't read is an error, and left as it is.
    fn take_in_outside(&self) -> Result<Option<usize>, SessionError> {
        let mut inner = self.inner();
        if inner.came_back().is_some_and(|said| said.waiting) {
            return Ok(None);
        }
        let Inner { doc, folder, .. } = &mut *inner;
        let taken = folder
            .as_mut()
            .map_or(Ok(None), |folder| folder.take_in_changed(doc, Drive::Optional));
        inner.keep_found();
        taken
    }

    /// Import session text from `file`: its differences from the project
    /// now applied as one undo step. The folder's own text file, imported,
    /// counts as saved. Gives how many actions it took.
    #[tracing::instrument(skip(self), fields(file = %file.display()))]
    pub fn import(&self, file: &Path) -> Result<usize, SessionError> {
        let mut text = read_text(file)?;
        let count = {
            let mut inner = self.inner();
            let Inner { doc, folder, .. } = &mut *inner;
            let now = doc.state();
            let mut own = None;
            if let Some(folder) = folder
                && fs::canonicalize(file).ok() == fs::canonicalize(folder.text_file()).ok()
                && let (stamps, Some(disk)) = OnDisk::read(&folder.path, file)?
            {
                // What's imported is what's noted, not a write since.
                text = disk.joined(&folder.path, &now)?;
                own = Some((stamps, disk));
            }
            let actions = session_text::import(&text, &now).map_err(|error| SessionError::Text { path: shown(file), error })?;
            if !actions.is_empty() {
                doc.execute_all(&actions)
                    .map_err(|why| SessionError::Refused { path: shown(file), why })?;
            }
            if let Some(folder) = folder {
                folder.keep(doc);
                folder.check()?;
                if let Some((stamps, disk)) = own {
                    folder.note_written(&disk.written(&text))?;
                    folder.note_finished(&text)?;
                    folder.seen = stamps;
                    folder.now_clean(doc.version());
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
            fresh: true,
            kept: kept::Kept::untitled("Untitled", version),
        }
    }

    /// [`SessionHistory::save`]'s work: somebody else's changes come in on
    /// the way, whether or not it's then saved.
    fn save(&mut self) -> Result<PathBuf, SessionError> {
        let saved = self.write_out();
        self.keep_found();
        if saved.is_ok()
            && let Inner {
                doc, folder: Some(folder), ..
            } = self
        {
            folder.still_clean_at(doc.version());
            folder.put_beside_away();
        }
        saved
    }

    fn write_out(&mut self) -> Result<PathBuf, SessionError> {
        let Inner { doc, folder, .. } = self;
        let folder = folder.as_mut().ok_or(SessionError::NoFolder)?;
        folder.keep(doc);
        folder.check()?;
        let file = folder.text_file();
        for _ in 0..SAVE_TRIES {
            folder.take_in_changed(doc, Drive::Required)?;
            let version = doc.version();
            if folder.show.is_none()
                && folder
                    .saved_text
                    .as_ref()
                    .is_some_and(|(saved, stamps)| *saved == version && *stamps == folder.seen)
            {
                return Ok(file);
            }
            folder.being_written();
            if folder.write_texts(doc)? {
                folder.saved_text = folder.show.is_none().then_some((version, folder.seen));
                return Ok(file);
            }
        }
        Err(SessionError::File {
            path: shown(&file),
            why: std::io::Error::other("something else keeps writing it"),
        })
    }

    /// No folder, and nothing ever done in it.
    fn is_blank(&self) -> bool {
        // A version counts each peer's changes: with none, it's the one
        // byte that says so.
        self.folder.is_none() && self.doc.version().len() <= 1
    }

    /// Take in other copies' `updates`, kept in the history like any step.
    /// What's in stays in: another song's are [`sift`]ed out before.
    fn take_in(&mut self, updates: Vec<Update>) -> Result<(), SyncError> {
        let changes: Vec<Vec<u8>> = updates.into_iter().map(|update| update.0).collect();
        let taken = {
            let _span = tracing::info_span!(
                "history.import",
                changes = changes.len(),
                bytes = changes.iter().map(Vec::len).sum::<usize>()
            )
            .entered();
            self.about_to_change();
            self.doc.receive(&changes)
        };
        let _span = tracing::info_span!("history.keep").entered();
        self.keep();
        taken.map_err(|refused| SyncError::NotAnUpdate { index: refused.index })
    }

    /// Append to the history whatever it lacks.
    fn keep(&mut self) {
        let Inner { doc, folder, .. } = self;
        if let Some(folder) = folder {
            folder.keep(doc);
        }
    }
}

/// Take out of `updates` whatever is of another song than the one `begun`,
/// whatever name it came under: what begins as much as is given with it.
fn sift(begun: Option<&(Begun, usize)>, updates: &mut Vec<Update>) -> Result<(), SyncError> {
    let Some((begun, most)) = begun else { return Ok(()) };
    let (mut index, mut refused) = (0, None);
    updates.retain(|update| {
        let is_another = begun.begins(&update.0).much >= *most;
        if is_another {
            refused.get_or_insert(index);
            tracing::warn!(
                bytes = update.0.len(),
                "another song was sent as this one: refused, nothing of it was taken in"
            );
        }
        index += 1;
        !is_another
    });
    refused.map_or(Ok(()), |index| Err(SyncError::NotAnUpdate { index }))
}

/// A prepared song can still play from memory when its drive is away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drive {
    Optional,
    Required,
}

/// How many times a save starts again when somebody else writes the text
/// while it does.
const SAVE_TRIES: usize = 3;

impl Folder {
    fn text_file(&self) -> PathBuf {
        self.path.join(&self.text)
    }

    /// A folder's history, `store`, holding the document at `kept`,
    /// `since_snapshot` updates past its last snapshot.
    fn new(path: &Path, store: Store, kept: Vec<u8>, since_snapshot: i64) -> Folder {
        // Not 0: that's before any, for a file opened again ([`returned`]).
        let kept = Upto { append: 1, version: kept };
        Folder {
            path: path.to_path_buf(),
            name: name_of(path),
            text: format!("{}.{EXTENSION}", name_of(path)).into(),
            before: own_file::Before::default(),
            file: file_id(&path.join(HISTORY)),
            recovery: None,
            away: Default::default(),
            store: writer::Writer::new(store),
            waiting: batch::Waiting::default(),
            confirmed: std::sync::Arc::new(Mutex::new(kept.clone())),
            kept,
            last_append: 1,
            append_failed: std::sync::Arc::default(),
            once_written: std::sync::Arc::default(),
            since_snapshot,
            first_snapshot: Default::default(),
            show: None,
            seen: Stamps::default(),
            saved_text: None,
            back: came_back::Back::default(),
            back_again: returned::Return::default(),
        }
    }

    /// An open descriptor can outlive its mount. Never confirm an append
    /// to the old volume or recreate the song on the mount point beneath it.
    fn check_drive(path: &Path, opened: Option<FileId>) -> Result<(), StoreError> {
        if opened.is_some() && file_id(path) != opened {
            return Err(StoreError::Unwritten(format!(
                "{} is missing or replaced. Reconnect the original drive or save a copy.",
                path.display()
            )));
        }
        Ok(())
    }

    /// Whether another song's history is where this one's was: an older copy
    /// put back in its place, or a new song given the name after this one was
    /// renamed. None there at all (a disk unplugged) is still this one.
    fn is_replaced(&self) -> bool {
        let now = file_id(&self.path.join(HISTORY));
        self.file.zip(now).is_some_and(|(was, now)| was != now)
    }

    /// The light show's file, when the song plays one of its own.
    fn show_file(&self) -> Option<PathBuf> {
        self.show.as_ref().map(|name| session_text::light_show::file(&self.path, name))
    }

    /// The text files taken in when somebody else wrote them since they
    /// were last read or written here: how many actions it took.
    fn take_in_changed(&mut self, doc: &mut LoroProject, drive: Drive) -> Result<Option<usize>, SessionError> {
        let path = self.path.join(HISTORY);
        if let Err(why) = Self::check_drive(&path, self.file) {
            // A prepared song with pending edits stays available in memory.
            if drive == Drive::Optional {
                return Ok(None);
            }
            return Err(history_error(&path)(why));
        }
        let (before, now) = (self.seen, Stamps::of(self));
        if before == now {
            return Ok(None);
        }
        let taken = match OnDisk::read(&self.path, &self.text_file()) {
            Ok((stamps, disk)) => {
                let taken = match &disk {
                    Some(disk) => disk::writes(self).and_then(|saved| disk::take_in(doc, self, disk, &saved)),
                    None => Ok(None),
                };
                taken.map(|taken| (stamps, disk, taken))
            }
            Err(why) => Err(why),
        };
        match taken {
            Ok((stamps, disk, taken)) => {
                self.seen = stamps;
                if self.show.as_deref() != disk.as_ref().and_then(OnDisk::show_name) {
                    // One chosen here, which the text doesn't name yet: its
                    // file was read as it was chosen, not now.
                    if now.show.is_some() && now.show != before.show {
                        disk::keep_aside(self.show_file())?;
                    }
                    self.seen.show = Stamps::of(self).show;
                }
                Ok(taken)
            }
            Err(why) => Err(why),
        }
    }

    /// `state` written as the song's text and, when it plays a show of its
    /// own file, the show's; the two joined are what the history notes.
    /// `false` when somebody else wrote one of them meanwhile: what they
    /// wrote is there, to be taken in.
    fn write_texts(&mut self, doc: &LoroProject) -> Result<bool, SessionError> {
        let history = self.path.join(HISTORY);
        let (text, joined, show) = match &self.show {
            Some(name) => {
                let (song, show) = session_text::light_show::split(&doc.state());
                let (song, show) = (session_text::to_text(&song), session_text::to_text(&show));
                let file = session_text::light_show::file(&self.path, name);
                let joined =
                    session_text::light_show::join(&song, &show).map_err(|error| SessionError::Text { path: shown(&file), error })?;
                (session_text::light_show::choosing(&song, name), joined, Some((file, show)))
            }
            None => {
                let text = session_text::to_text(&doc.state());
                (text.clone(), text, None)
            }
        };
        let written = Written {
            text: joined,
            song: hash_of(&text),
            show: show.as_ref().map(|(_, show)| hash_of(show)),
            after: None,
        };
        let start = std::time::Instant::now();
        self.note_written(&written)?;
        let recorded = start.elapsed();
        if let Some((file, show)) = show {
            if let Some(dir) = file.parent() {
                fs::create_dir_all(dir).map_err(file_error(dir))?;
            }
            let Some(stamp) = write_over(&file, &show, self.seen.show)? else {
                return Ok(false);
            };
            self.seen.show = stamp;
        }
        let mut synced = recorded;
        let Some(stamp) = disk::publish(&self.text_file(), &text, self.seen.song, || {
            synced = start.elapsed();
            self.note_finished(&written.text)?;
            self.store.store().checkpoint().map_err(history_error(&history))
        })?
        else {
            return Ok(false);
        };
        self.seen.song = stamp;
        tracing::info!(?recorded, sync = ?(synced-recorded), finish = ?(start.elapsed()-synced), "committed session");
        Ok(true)
    }

    /// Seal the batch for the encoded revision. Later edits form a new
    /// batch behind this save, so their sequence numbers cannot leak into
    /// its save point. Only the writer touches the disk.
    fn queue_save(&mut self, state: Option<ProjectState>) -> std::sync::mpsc::Receiver<Result<Option<disk::Stamp>, SessionError>> {
        let file = self.text_file();
        let history = self.path.join(HISTORY);
        let opened = self.file;
        let seen = self.seen.song;
        let name = self.file_name();
        self.waiting = batch::Waiting::default();
        self.store.at_boundary(move |store| {
            let store = store.map_err(history_error(&history))?;
            Self::check_drive(&history, opened).map_err(history_error(&history))?;
            if stamp(&file) != seen {
                return Ok(None);
            }
            let Some(state) = state else { return Ok(Some(seen)) };
            let start = std::time::Instant::now();
            let text = session_text::to_text(&state);
            tracing::info!(
                elapsed_ms = start.elapsed().as_millis() as u64,
                bytes = text.len(),
                "encoded session"
            );
            drop(state);
            let written = Written {
                song: hash_of(&text),
                text,
                show: None,
                after: None,
            };
            store.put_write(&written).map_err(history_error(&history))?;
            disk::publish(&file, &written.text, seen, || {
                let finish = || -> store::StoreResult<()> {
                    store.save_point(store.last_update()?, &written.song, &name)?;
                    store.set_saved_by(VERSION)?;
                    store.write_finished()?;
                    store.checkpoint()
                };
                finish().map_err(history_error(&history))
            })
        })
    }

    /// Note text files about to be written, or as they were read.
    fn note_written(&self, written: &Written) -> Result<(), SessionError> {
        let history = self.path.join(HISTORY);
        self.store.store().put_write(written).map_err(history_error(&history))
    }

    /// The files last noted say `text`, all that's in the document: none
    /// noted before them matter.
    fn note_finished(&self, text: &str) -> Result<(), SessionError> {
        self.note_save(text)?;
        let history = self.path.join(HISTORY);
        self.store.store().set_saved_by(VERSION).map_err(history_error(&history))?;
        self.store.store().write_finished().map_err(history_error(&history))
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
        if version == self.kept.version {
            return;
        }
        self.last_append += 1;
        let upto = Upto {
            append: self.last_append,
            version,
        };
        let from = std::mem::replace(&mut self.kept, upto.clone());
        self.since_snapshot += 1;
        let snapshot = (self.since_snapshot >= SNAPSHOT_EVERY).then(|| doc.snapshot());
        if snapshot.is_some() {
            self.since_snapshot = 0;
        }
        if !self.waiting.push(doc, from, upto, retrying, snapshot) {
            return;
        }
        let waiting = self.waiting.clone();
        let (confirmed, failed, once_written) = (self.confirmed.clone(), self.append_failed.clone(), self.once_written.clone());
        let path = self.path.join(HISTORY);
        let opened = self.file;
        let away = self.away.clone();
        self.store.write("a change", move |store| {
            let batch::Batch {
                from,
                upto,
                updates,
                snapshot,
                ..
            } = waiting.take();
            let appended = store.append_batch(updates, snapshot);
            if appended.is_err() {
                failed.store(true, Ordering::Release);
                return appended;
            }
            // Written after one that wasn't: the file lacks what's between,
            // so it's known to have no more than before, and it's all
            // written again from there with the next.
            let mut confirmed = confirmed.lock().unwrap_or_else(PoisonError::into_inner);
            if confirmed.append < from.append {
                failed.store(true, Ordering::Release);
                return Err(StoreError::Unwritten("a change before it wasn't written".into()));
            }
            *confirmed = upto;
            drop(confirmed);
            waiting.written();
            let missing = Self::check_drive(&path, opened).is_err();
            away.store(missing, Ordering::Release);
            if missing {
                return Ok(());
            }
            for then in std::mem::take(&mut *once_written.lock().unwrap_or_else(PoisonError::into_inner)) {
                then();
            }
            Ok(())
        });
    }

    /// All of `doc` written, and waited for, as far as it can be. What's
    /// queued may be done just as the file is opened again ([`returned`]), or
    /// be refused: what the file is then found to lack is written after it.
    fn write_all(&mut self, doc: &LoroProject) {
        for _ in 0..2 {
            // Another file now or not, `keep` queues what it's known to lack.
            self.opened_again();
            self.keep(doc);
            self.store.flush();
        }
    }

    /// Whether the history file has all of `doc`, by what's known of it:
    /// nothing is waited for, and still being written is not yet.
    fn is_written(&self, doc: &LoroProject) -> bool {
        self.confirmed.try_lock().is_ok_and(|upto| doc.is_at(&upto.version))
            && self.store.failed().is_none()
            && self.waiting.age().is_none()
    }

    /// Whether the song, as it is in its place on disk, has all of `doc`.
    fn is_whole(&self, doc: &LoroProject) -> bool {
        // Written, but where the song was: not in what's there now.
        self.is_written(doc) && !self.away.load(std::sync::atomic::Ordering::Acquire)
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

    /// The files hold `text` now, as of the last update.
    fn note_save(&self, text: &str) -> Result<(), SessionError> {
        let history = self.path.join(HISTORY);
        let store = self.store.store();
        let upto = store.last_update().map_err(history_error(&history))?;
        store
            .save_point(upto, &hash_of(text), &self.file_name())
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

    fn receive(&self, mut updates: Vec<Update>) -> Result<(), SyncError> {
        let taken = {
            let mut sifted = Ok(());
            let mut inner = loop {
                let (id, begun) = {
                    let inner = self.inner();
                    (inner.id, self.held_to(&inner))
                };
                sifted = sifted.and(sift(begun.as_ref(), &mut updates));
                let inner = self.inner();
                // Another took its place meanwhile: held to that one.
                if inner.id == id {
                    break inner;
                }
            };
            sifted.and(inner.take_in(updates))
        };
        self.changed();
        taken
    }

    fn put_back(&self) -> Option<Update> {
        self.inner().doc.take_put_back().map(Update)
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

    fn prepare_batch(&self, _actions: Vec<ProjectAction>) -> Option<project::ProjectState> {
        None
    }

    fn remember_as(&self, owner: u64) {
        self.inner().doc.remember_as(owner);
    }

    fn steps(&self, offset: usize, limit: usize) -> project::SharedSteps {
        self.inner().doc.steps(offset, limit)
    }

    fn skipped(&self) -> Option<project::Skipped> {
        self.inner().doc.skipped()
    }

    fn take_replaced(&self) -> Vec<project::Replaced> {
        self.inner().doc.take_replaced()
    }

    fn step_view(&self) -> Option<project::StepView> {
        None
    }

    fn latest(&self) -> project::Latest {
        project::Latest::now(self.state())
    }

    fn begin_named_group(&self, name: &str) {
        self.inner().doc.begin_named_group(name);
        self.hold();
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
