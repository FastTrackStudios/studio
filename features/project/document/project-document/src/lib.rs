//! The project as a shared document, in memory: one person's copy, its
//! changes as bytes to send to every other copy. The document itself (its
//! layout in Loro, an action stored as the difference it makes, undo per
//! copy) is `loro-project`'s, so a copy kept on disk (`session-history`)
//! is the same document.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use loro_project::LoroProject;
use project::{Latest, ProjectAction, ProjectError, ProjectState};
use sync::{SyncError, Update, Version};
use track::{TrackAction, TrackError, Tracks};

/// A read, and the state of the document it was read at.
type Read = Arc<Mutex<Option<(Vec<u8>, ProjectState)>>>;

/// Something that wants to know the project changed: the engine.
type Follower = Box<dyn Fn(&ProjectState) + Send + Sync>;

/// One person's copy of the project.
pub struct ProjectDocument {
    inner: Mutex<LoroProject>,
    followers: Mutex<Vec<Follower>>,
    /// Another copy, read on a thread of its own ([`ProjectDocument::read_apart`]).
    reader: OnceLock<Reader>,
}

/// A second copy of the project on a thread of its own, sent every change
/// this copy takes or makes, and read there after each: what
/// [`ProjectDocument::latest`] answers while this copy hasn't read a change
/// yet, and what this copy takes as its own read once it's at the same
/// state (reading 25,000 items after a change from elsewhere is 10 to 15
/// ms, which a window's frame can't wait for).
struct Reader {
    feed: Option<std::sync::mpsc::Sender<Vec<u8>>>,
    /// The reader's last read, and the state it was read at.
    read: Read,
    /// What the reader has been sent (this copy's version then).
    sent: Mutex<Vec<u8>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Reader {
    fn drop(&mut self) {
        drop(self.feed.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Reader {
    /// A reader starting from `snapshot` (the copy as it is).
    fn start(peer: u64, snapshot: Vec<u8>, version: Vec<u8>) -> Reader {
        let (feed, changes) = std::sync::mpsc::channel::<Vec<u8>>();
        let read: Read = Arc::default();
        let out = read.clone();
        let thread = std::thread::Builder::new()
            .name("project-reader".into())
            .spawn(move || {
                let mut copy = LoroProject::new(peer);
                let _ = copy.import_all(&[snapshot]);
                while let Ok(first) = changes.recv() {
                    let mut batch = vec![first];
                    batch.extend(changes.try_iter());
                    let _ = copy.receive(&batch);
                    let project = {
                        let _span = tracing::info_span!("project.read.apart", changes = batch.len()).entered();
                        copy.state()
                    };
                    *out.lock().unwrap_or_else(PoisonError::into_inner) = Some((copy.at(), project));
                }
            })
            .ok();
        Reader { feed: Some(feed), read, sent: Mutex::new(version), thread }
    }

    /// Send the reader what `copy` has that it hasn't been sent.
    fn feed(&self, copy: &LoroProject) {
        let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        let missing = copy.missing_from(&sent);
        *sent = copy.version();
        if let Some(feed) = &self.feed {
            let _ = feed.send(missing);
        }
    }

    /// Have `copy` take the reader's last read as its own, when it's at the
    /// same state. Whether it did.
    fn lend(&self, copy: &LoroProject) -> bool {
        let read = self.read.lock().unwrap_or_else(PoisonError::into_inner).clone();
        read.is_some_and(|(at, project)| copy.adopt(&at, project))
    }
}

impl ProjectDocument {
    /// A new, empty copy. `peer` is different on every device and for every person.
    pub fn new(peer: u64) -> ProjectDocument {
        ProjectDocument {
            inner: Mutex::new(LoroProject::new(peer)),
            followers: Mutex::new(Vec::new()),
            reader: OnceLock::new(),
        }
    }

    /// From now on, read what arrives from elsewhere on a thread of its
    /// own (a window's copy): [`latest`](Self::latest) answers at once,
    /// with the last read while the next is made. Best made while the
    /// copy is small (it starts from a copy of all of it).
    pub fn read_apart(&self, peer: u64) {
        let copy = self.copy();
        let _ = self.reader.set(Reader::start(peer, copy.snapshot(), copy.version()));
    }

    /// The project as last read, at once ([`project::Project::latest`]).
    pub fn latest(&self) -> Latest {
        let copy = self.copy();
        let Some(reader) = self.reader.get() else { return Latest::now(copy.state()) };
        if copy.is_read() || reader.lend(&copy) {
            return Latest::now(copy.state());
        }
        match copy.last_read() {
            Some(project) => Latest { project, current: false },
            None => Latest::now(copy.state()),
        }
    }

    /// The copy, after a change to it: the reader sent what changed.
    fn fed(&self, copy: &LoroProject) {
        if let Some(reader) = self.reader.get() {
            reader.feed(copy);
        }
    }

    /// The copy, its reader's last read taken first when it's of now.
    fn read_copy(&self) -> MutexGuard<'_, LoroProject> {
        let copy = self.copy();
        if let Some(reader) = self.reader.get()
            && !copy.is_read()
        {
            reader.lend(&copy);
        }
        copy
    }

    fn copy(&self) -> MutexGuard<'_, LoroProject> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Call `follower` with the project after every change to this copy:
    /// an action, an undo, or changes from another copy.
    pub fn on_change(&self, follower: impl Fn(&ProjectState) + Send + Sync + 'static) {
        self.followers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Box::new(follower));
    }

    fn changed(&self) {
        let followers = self.followers.lock().unwrap_or_else(PoisonError::into_inner);
        if followers.is_empty() {
            return;
        }
        let project = self.state();
        for follower in followers.iter() {
            follower(&project);
        }
    }

    /// The project as this copy has it, made valid by the contract's rules.
    pub fn state(&self) -> ProjectState {
        self.read_copy().state()
    }

    /// Run actions as one step. Returns the bytes of the change, to send
    /// to every other copy. Undo and redo are steps of their own; in a
    /// batch with other actions they're refused as nothing to undo.
    pub fn execute_all(&self, actions: &[ProjectAction]) -> Result<Vec<u8>, ProjectError> {
        let change = {
            let mut copy = self.read_copy();
            let change = copy.execute_all(actions)?;
            self.fed(&copy);
            change
        };
        self.changed();
        Ok(change)
    }

    /// Take in changes from other copies, as one batch.
    pub fn import_all(&self, changes: &[Vec<u8>]) {
        let mut copy = self.copy();
        if let Err(error) = copy.import_all(changes) {
            // Bytes that aren't changes (corrupt, or not ours) are dropped.
            debug_assert!(false, "import failed: {error}");
        }
        self.fed(&copy);
        drop(copy);
        self.changed();
    }

    /// What this copy has seen, encoded.
    pub fn version(&self) -> Vec<u8> {
        self.copy().version()
    }

    /// What this copy has that a copy at `their_version` lacks.
    pub fn missing_from(&self, their_version: &[u8]) -> Vec<u8> {
        self.copy().missing_from(their_version)
    }
}

/// A copy of the project, to the others: what it has, what another copy
/// lacks, and taking in what arrived (`sync`'s promises,
/// `tests/conformance.rs`).
impl sync::SharedDocument for ProjectDocument {
    fn version(&self) -> Version {
        Version(ProjectDocument::version(self))
    }

    fn updates_since(&self, theirs: Version) -> Result<Option<Update>, SyncError> {
        let missing = self.copy().updates_since(&theirs.0).map_err(|_| SyncError::NotAVersion)?;
        Ok(missing.map(Update))
    }

    fn receive(&self, updates: Vec<Update>) -> Result<(), SyncError> {
        let changes: Vec<Vec<u8>> = updates.into_iter().map(|update| update.0).collect();
        let taken = {
            let mut copy = self.copy();
            let taken = copy.receive(&changes);
            self.fed(&copy);
            taken
        };
        self.changed();
        taken.map_err(|refused| SyncError::NotAnUpdate { index: refused.index })
    }
}

impl project::Project for ProjectDocument {
    fn execute(&self, action: ProjectAction) -> Result<(), ProjectError> {
        self.execute_all(&[action]).map(drop)
    }

    fn execute_all(&self, actions: Vec<ProjectAction>) -> Result<(), ProjectError> {
        ProjectDocument::execute_all(self, &actions).map(drop)
    }

    fn state(&self) -> ProjectState {
        ProjectDocument::state(self)
    }

    fn latest(&self) -> Latest {
        ProjectDocument::latest(self)
    }
}

impl track::TrackList for ProjectDocument {
    fn execute(&self, action: TrackAction) -> Result<(), TrackError> {
        match self.execute_all(&[action.into()]) {
            Ok(_) => Ok(()),
            Err(ProjectError::Track(error)) => Err(error),
            Err(other) => unreachable!("a track action is refused only by the track rule: {other}"),
        }
    }

    fn tracks(&self) -> Tracks {
        self.state().tracks
    }
}
