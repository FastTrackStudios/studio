//! The project as a shared document, in memory: one person's copy, its
//! changes as bytes to send to every other copy. The document itself (its
//! layout in Loro, an action stored as the difference it makes, undo per
//! copy) is `loro-project`'s, so a copy kept on disk (`session-history`)
//! is the same document.
//!
//! A window's copy ([`ProjectDocument::read_apart`]) never makes the
//! window wait: what arrives from elsewhere is read on a thread of its own
//! ([`Reader`]), and a large arrival (a session joined, half a second to
//! take in) is taken in on another, the window drawing what it last read
//! meanwhile.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};

use loro_project::LoroProject;
use project::{Latest, ProjectAction, ProjectError, ProjectState};
use sync::{SyncError, Update, Version};
use track::{TrackAction, TrackError, Tracks};

/// A read, and the state of the document it was read at.
type Read = Arc<Mutex<Option<(Vec<u8>, ProjectState)>>>;

/// Something that wants to know the project changed: the engine.
type Follower = Box<dyn Fn(&ProjectState) + Send + Sync>;

/// The most a window's copy takes in on the caller's thread at once,
/// bytes: more is taken in on a thread of its own.
const TAKEN_HERE: usize = 256 * 1024;

/// A change this large is remembered once taken in, bytes.
const REMEMBERED: usize = 64 * 1024;

/// A number for `change`'s bytes.
fn hash_of(change: &[u8]) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    change.hash(&mut hasher);
    hasher.finish()
}

/// One person's copy of the project.
pub struct ProjectDocument {
    /// A worker already encoded this step. Hand the bytes to the window
    /// once, and only for this exact version interval.
    publication: Mutex<Option<Publication>>,
    prepared: Mutex<Option<loro_project::PreparedBatch>>,
    /// One reversible presentation, keyed by the last completed write.
    view: Arc<View>,
    inner: Arc<Mutex<LoroProject>>,
    followers: Mutex<Vec<Follower>>,
    /// Another copy, read on a thread of its own ([`ProjectDocument::read_apart`]).
    reader: OnceLock<Arc<Reader>>,
    /// What arrived while a large arrival was being taken in apart: taken
    /// in after it.
    waiting: Arc<Mutex<Vec<Vec<u8>>>>,
    /// The last project answered and the copy's last version, for when the
    /// copy is busy taking something in.
    answered: Mutex<(Option<ProjectState>, Vec<u8>)>,
    /// Large changes taken in, by a hash of their bytes: the same sent again
    /// (a whole session, to a copy that said it had nothing while it took
    /// it in) is passed over, not taken in again (0.4 s for nothing).
    taken: Mutex<std::collections::HashSet<u64>>,
}

type View = Mutex<Option<(Vec<u8>, project::StepView)>>;

/// Every incoming commit passes here while its writer lock is held.
/// A read, a duplicate or a heartbeat must not cancel queued reversals.
fn after_receive(view: &View, copy: &LoroProject) {
    let stale = view
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take_if(|(version, _)| !copy.is_at(version));
    drop(stale);
}

struct Publication {
    from: Vec<u8>,
    to: Vec<u8>,
    update: Update,
}

/// A second copy of the project on a thread of its own, sent every change
/// this copy takes or makes, and read there after each: what
/// [`ProjectDocument::latest`] answers while this copy hasn't read a change
/// yet, and what this copy takes as its own read once it's at the same
/// state (reading 25,000 items after a change from elsewhere is 10 to 15
/// ms, which a window's frame can't wait for).
struct Reader {
    /// Once a populated window is current, prepare its item index once.
    items: std::sync::Once,
    feed: Option<std::sync::mpsc::Sender<Fed>>,
    /// The reader's last read, and the state it was read at.
    read: Read,
    /// What the reader has been sent (this copy's version then).
    sent: Mutex<Vec<u8>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// What the reader is sent.
enum Fed {
    PrepareItems(Box<dyn FnOnce() -> usize + Send>),
    /// What the copy has that the reader lacks.
    Changes(Vec<u8>, Option<std::sync::Weak<ProjectState>>),
    /// The copy itself, folded (a shallow song the reader hasn't reached:
    /// changes would carry none of it): the reader starts again from it.
    Whole(Vec<u8>),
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
    /// `None` for a copy with nothing in it.
    fn start(peer: u64, snapshot: Option<Vec<u8>>, version: Vec<u8>, initial: Option<LoroProject>) -> Reader {
        let (feed, fed) = std::sync::mpsc::channel::<Fed>();
        let read: Read = Arc::default();
        let out = read.clone();
        let thread = std::thread::Builder::new()
            .name("project-reader".into())
            .spawn(move || {
                let mut copy = initial.unwrap_or_else(|| LoroProject::new(peer));
                if let Some(snapshot) = snapshot {
                    let _ = copy.import_all(&[snapshot]);
                }
                while let Ok(first) = fed.recv() {
                    let mut batch: Vec<Vec<u8>> = Vec::new();
                    let mut retained = None;
                    let mut replaced = false;
                    for next in std::iter::once(first).chain(fed.try_iter()) {
                        match next {
                            Fed::PrepareItems(prepare) => {
                                prepare();
                            }
                            Fed::Changes(changes, side) => {
                                retained = side;
                                batch.push(changes);
                            }
                            Fed::Whole(whole) => {
                                copy = LoroProject::new(peer);
                                let _ = copy.import_all(&[whole]);
                                batch.clear();
                                retained = None;
                                replaced = true;
                            }
                        }
                    }
                    if !replaced && batch.is_empty() {
                        continue;
                    }
                    let _ = copy.receive(&batch);
                    let project = {
                        let _span = tracing::info_span!("project.read.apart", changes = batch.len()).entered();
                        copy.raw()
                    };
                    // A reader materialises a step into a new list. Keep the
                    // window's list if every item matches, so accepting the
                    // read cannot evict both sides of the displayed edit.
                    // All other fields always come from this actual read.
                    let mut project = project;
                    if let Some(side) = retained.and_then(|side| side.upgrade())
                        && !project.items.shares(&side.items)
                        && tracing::info_span!("project.read.same_items").in_scope(|| project.items == side.items)
                    {
                        project.items = side.items.clone();
                        // The next read starts from this list too: one that
                        // changes no item then answers the window's own.
                        copy.adopt(&copy.at(), project.clone());
                    }
                    *out.lock().unwrap_or_else(PoisonError::into_inner) = Some((copy.at(), project));
                }
            })
            .ok();
        Reader {
            items: std::sync::Once::new(),
            feed: Some(feed),
            read,
            sent: Mutex::new(version),
            thread,
        }
    }

    /// Send the reader what `copy` has that it hasn't been sent: the copy
    /// whole when it's a shallow song the reader hasn't reached.
    fn feed(&self, copy: &LoroProject, step: Option<(&[u8], &[u8])>, retained: Option<std::sync::Weak<ProjectState>>) {
        let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        let fed = if copy.is_folded_past(&sent) {
            Fed::Whole(copy.shallow_snapshot())
        } else if let Some((from, bytes)) = step
            && from == *sent
        {
            Fed::Changes(bytes.to_vec(), retained)
        } else {
            Fed::Changes(copy.missing_from(&sent), retained)
        };
        *sent = copy.version();
        if let Some(feed) = &self.feed {
            let _ = feed.send(fed);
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
        Self::from_copy(LoroProject::new(peer))
    }

    /// Start with the local session's existing read. The normal carrier
    /// still reconciles anything that changed between the fork and join.
    pub fn local(copy: LoroProject, peer: u64, apart: bool) -> Self {
        let reader = apart.then(|| copy.for_window(peer));
        let document = Self::from_copy(copy);
        match reader {
            Some(Some(initial)) => {
                let version = initial.version();
                let _ = document.reader.set(Arc::new(Reader::start(peer, None, version, Some(initial))));
            }
            Some(None) => document.read_apart(peer),
            None => {}
        }
        document
    }

    fn from_copy(copy: LoroProject) -> Self {
        ProjectDocument {
            inner: Arc::new(Mutex::new(copy)),
            followers: Mutex::new(Vec::new()),
            reader: OnceLock::new(),
            waiting: Arc::default(),
            publication: Mutex::default(),
            prepared: Mutex::default(),
            view: Arc::default(),
            answered: Mutex::default(),
            taken: Mutex::default(),
        }
    }

    /// From now on, read what arrives from elsewhere on a thread of its
    /// own, and take a large arrival in on another (a window's copy):
    /// [`latest`](Self::latest) answers at once, with the last read while
    /// the next is made. Best made while the copy is small (it starts from
    /// a copy of all of it).
    pub fn read_apart(&self, peer: u64) {
        let copy = self.copy();
        // An empty copy isn't exported: Loro then takes a shallow song (one
        // folded when its history was compacted) as nothing, without error.
        let snapshot = (!copy.is_empty()).then(|| copy.snapshot());
        let _ = self.reader.set(Arc::new(Reader::start(peer, snapshot, copy.version(), None)));
    }

    /// The project as last read, at once ([`project::Project::latest`]).
    pub fn latest(&self) -> Latest {
        let _span = tracing::info_span!("project.latest").entered();
        let Some(reader) = self.reader.get() else {
            return Latest::now(self.copy().state());
        };
        // Taking something large in: what was answered last.
        let Some(copy) = self.try_copy() else {
            return self.answered_before();
        };
        let latest = if copy.is_read() || reader.lend(&copy) {
            Latest::now(copy.state())
        } else {
            match copy.last_read() {
                Some(project) => Latest { project, current: false },
                // Nothing read yet, and it's being read apart.
                None => Latest {
                    project: ProjectState::default(),
                    current: false,
                },
            }
        };
        if latest.current && !latest.project.items.all().is_empty() {
            reader.items.call_once(|| {
                if let Some(feed) = &reader.feed {
                    let _ = feed.send(Fed::PrepareItems(Box::new(copy.prepare_items())));
                }
            });
        }
        self.answered.lock().unwrap_or_else(PoisonError::into_inner).0 = Some(latest.project.clone());
        latest
    }

    /// The project answered last, as behind: the copy is busy.
    fn answered_before(&self) -> Latest {
        let project = self
            .answered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .clone()
            .unwrap_or_default();
        Latest { project, current: false }
    }

    /// The copy, after a change to it: the reader sent what changed.
    fn fed(&self, copy: &LoroProject) {
        if let Some(reader) = self.reader.get() {
            reader.feed(copy, None, None);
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

    /// The copy, waiting for it while it's busy, with what arrived while it
    /// was taken in.
    fn copy(&self) -> MutexGuard<'_, LoroProject> {
        let mut copy = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        self.take_waiting(&mut copy);
        copy
    }

    /// The copy, unless it's busy taking something large in.
    fn try_copy(&self) -> Option<MutexGuard<'_, LoroProject>> {
        let mut copy = match self.inner.try_lock() {
            Ok(copy) => copy,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        self.take_waiting(&mut copy);
        Some(copy)
    }

    /// What arrived while the copy was busy, taken in.
    fn take_waiting(&self, copy: &mut LoroProject) {
        let waiting = std::mem::take(&mut *self.waiting.lock().unwrap_or_else(PoisonError::into_inner));
        if !waiting.is_empty() {
            let _ = copy.receive(&waiting);
            after_receive(&self.view, copy);
            self.fed(copy);
        }
    }

    /// Take `changes` in on a thread of their own (a window's copy, and
    /// they're large), the copy not held here. Whether they were sent there.
    fn take_in_apart(&self, changes: &[Vec<u8>]) -> bool {
        let Some(reader) = self.reader.get() else { return false };
        let (inner, waiting, reader, changes) = (self.inner.clone(), self.waiting.clone(), reader.clone(), changes.to_vec());
        let view = self.view.clone();
        let (started, ready) = std::sync::mpsc::channel::<()>();
        let spawned = std::thread::Builder::new().name("project-arriving".into()).spawn(move || {
            let mut copy = inner.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = started.send(());
            let _span = tracing::info_span!("project.arrive.apart", bytes = changes.iter().map(Vec::len).sum::<usize>()).entered();
            let _ = copy.receive(&changes);
            // And what arrived meanwhile, until nothing's waiting.
            loop {
                let after = std::mem::take(&mut *waiting.lock().unwrap_or_else(PoisonError::into_inner));
                if after.is_empty() {
                    break;
                }
                let _ = copy.receive(&after);
            }
            after_receive(&view, &copy);
            // Read here too, the first time (the whole session).
            if copy.last_read().is_none() {
                let _ = copy.state();
            }
            reader.feed(&copy, None, None);
        });
        // Once it holds the copy: whatever asks next finds it busy.
        spawned.is_ok() && ready.recv().is_ok()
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
        self.edit(actions, false)
    }

    fn write(&self, copy: &mut LoroProject, from: &[u8], actions: &[ProjectAction], window: bool) -> Result<Vec<u8>, ProjectError> {
        let view = || self.view.lock().unwrap_or_else(PoisonError::into_inner);
        let discarded = {
            let mut slot = view();
            if window
                && let [ProjectAction::History(direction)] = actions
                && let Some((version, pair)) = slot.as_mut()
                && copy.is_at(version)
                && pair.undone == (*direction == project::HistoryAction::Redo)
            {
                pair.undone = !pair.undone;
                pair.writing = true;
                None
            } else {
                slot.take()
            }
        };
        drop(discarded);
        let prepared = self.prepared.lock().unwrap_or_else(PoisonError::into_inner).take();
        let result = copy.execute_showing(actions, prepared, |before, after| {
            if window && before.snapshots.comparing.is_none() && after.snapshots.comparing.is_none() {
                let pair = project::StepView {
                    before: Arc::new(before.clone()),
                    after: Arc::new(after.clone()),
                    undone: false,
                    writing: true,
                };
                *view() = Some((from.to_vec(), pair));
            }
        });
        let mut slot = view();
        if let Some((version, pair)) = slot.as_mut() {
            let to = copy.version();
            if result.is_ok() && !copy.is_at(from) {
                *version = to;
                pair.writing = false;
            } else {
                *slot = None;
            }
        }
        result
    }

    fn edit(&self, actions: &[ProjectAction], publish: bool) -> Result<Vec<u8>, ProjectError> {
        let change = {
            let mut copy = tracing::debug_span!("document.edit", part = "copy").in_scope(|| self.read_copy());
            let from = copy.version();
            // A step belongs to the window that publishes it. Whether that
            // window reads remote updates in place or on another thread has
            // no bearing on the two local states it can display.
            let mut change = self.write(&mut copy, &from, actions, publish)?;
            // The list the window shows for this step, whichever step it is:
            // a reader that kept one of its own would hand it over at the
            // next edit of something else, and the layout be made again.
            let retained = if publish {
                self.view
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_ref()
                    .map(|(_, pair)| Arc::downgrade(if pair.undone { &pair.before } else { &pair.after }))
            } else {
                None
            };
            if let Some(reader) = self.reader.get() {
                tracing::debug_span!("document.edit", part = "feed").in_scope(|| reader.feed(&copy, Some((&from, &change)), retained));
            } else if let Some(side) = retained.and_then(|side| side.upgrade()) {
                // As on the reader thread, use the confirmed document's
                // fields. Preserve the layout only for identical items.
                let mut project = copy.raw();
                if !project.items.shares(&side.items) && project.items == side.items {
                    project.items = side.items.clone();
                    copy.adopt(&copy.at(), project);
                }
            }
            let to = copy.version();
            *self.publication.lock().unwrap_or_else(PoisonError::into_inner) = (publish && from != to && change.len() <= 32 * 1024 * 1024)
                .then(|| Publication {
                    from,
                    to,
                    update: Update(std::mem::take(&mut change)),
                });
            change
        };
        tracing::debug_span!("document.edit", part = "followers").in_scope(|| self.changed());
        Ok(change)
    }

    /// Take in changes from other copies, as one batch.
    pub fn import_all(&self, changes: &[Vec<u8>]) {
        let mut copy = self.copy();
        if let Err(error) = copy.import_all(changes) {
            // Bytes that aren't changes (corrupt, or not ours) are dropped.
            debug_assert!(false, "import failed: {error}");
        }
        after_receive(&self.view, &copy);
        self.fed(&copy);
        drop(copy);
        self.changed();
    }

    /// What this copy has seen, encoded; while it's busy taking something
    /// in, what it had seen before.
    pub fn version(&self) -> Vec<u8> {
        let Some(copy) = self.try_copy() else {
            return self.answered.lock().unwrap_or_else(PoisonError::into_inner).1.clone();
        };
        let version = copy.version();
        self.answered.lock().unwrap_or_else(PoisonError::into_inner).1.clone_from(&version);
        version
    }

    /// Whether this copy has all that a copy at `their_version` has.
    pub fn includes(&self, their_version: &[u8]) -> bool {
        self.copy().includes(their_version)
    }

    /// Whether all `change` adds to this copy is by authors `theirs` knows.
    pub fn adds_only_by(&self, change: &[u8], theirs: impl Fn(u64) -> bool) -> bool {
        self.copy().adds_only_by(change, theirs)
    }

    /// Shared history gained since a sync version, separate from personal Undo.
    pub fn steps_since(&self, version: &sync::Version) -> Result<Vec<loro_project::DocumentStep>, loro_project::NotAVersion> {
        self.copy().steps_since(&version.0)
    }

    /// All that was ever done here, as text that is the same wherever the
    /// same was done.
    pub fn history(&self) -> String {
        self.copy().history()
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
        // Busy taking something in: nothing now (asked again soon).
        let Some(copy) = self.try_copy() else { return Ok(None) };
        if let Some(step) = self
            .publication
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take_if(|step| step.from == theirs.0 && step.to == copy.version())
        {
            return Ok(Some(step.update));
        }
        let missing = copy.updates_since(&theirs.0).map_err(|_| SyncError::NotAVersion)?;
        Ok(missing.map(Update))
    }

    fn receive(&self, updates: Vec<Update>) -> Result<(), SyncError> {
        let mut changes: Vec<Vec<u8>> = updates.into_iter().map(|update| update.0).collect();
        // A large change taken in before, sent again: passed over.
        {
            let mut taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
            changes.retain(|change| change.len() < REMEMBERED || taken.insert(hash_of(change)));
        }
        if changes.is_empty() {
            return Ok(());
        }
        let taken = {
            // A window's copy busy taking something in: after it.
            let copy = if self.reader.get().is_some() {
                self.try_copy()
            } else {
                Some(self.copy())
            };
            let Some(mut copy) = copy else {
                self.waiting.lock().unwrap_or_else(PoisonError::into_inner).extend(changes);
                return Ok(());
            };
            if self.reader.get().is_some() && changes.iter().map(Vec::len).sum::<usize>() >= TAKEN_HERE {
                drop(copy);
                if self.take_in_apart(&changes) {
                    return Ok(());
                }
                copy = self.copy();
            }
            let taken = copy.receive(&changes);
            after_receive(&self.view, &copy);
            self.fed(&copy);
            taken
        };
        self.changed();
        taken.map_err(|refused| SyncError::NotAnUpdate { index: refused.index })
    }

    fn put_back(&self) -> Option<Update> {
        // Busy taking something in: with the next.
        self.try_copy()?.take_put_back().map(Update)
    }
}

impl project::Project for ProjectDocument {
    fn execute(&self, action: ProjectAction) -> Result<(), ProjectError> {
        self.edit(&[action], true).map(drop)
    }

    fn execute_all(&self, actions: Vec<ProjectAction>) -> Result<(), ProjectError> {
        self.edit(&actions, true).map(drop)
    }

    fn state(&self) -> ProjectState {
        ProjectDocument::state(self)
    }

    fn latest(&self) -> Latest {
        ProjectDocument::latest(self)
    }

    fn prepare_batch(&self, actions: Vec<ProjectAction>) -> Option<project::ProjectState> {
        // Take the reads under the lock. The work itself leaves the
        // writer free to accept another action or a collaborator's edit.
        let prepare = self.read_copy().prepare_batch(actions);
        let batch = prepare()?;
        let state = batch.result().clone();
        *self.prepared.lock().unwrap_or_else(PoisonError::into_inner) = Some(batch);
        Some(state)
    }

    fn remember_as(&self, owner: u64) {
        self.copy().remember_as(owner);
    }

    fn steps(&self, offset: usize, limit: usize) -> project::SharedSteps {
        self.copy().steps(offset, limit)
    }

    fn skipped(&self) -> Option<project::Skipped> {
        self.copy().skipped()
    }

    fn take_replaced(&self) -> Vec<project::Replaced> {
        self.copy().take_replaced()
    }

    fn step_view(&self) -> Option<project::StepView> {
        // A reader or the next serial write can own the document for a
        // long time. Its lock says nothing about whether this pair is
        // still valid. Writers update this slot before releasing it.
        self.view
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|(_, pair)| pair.clone())
    }

    fn begin_named_group(&self, name: &str) {
        let mut copy = self.read_copy();
        *self.view.lock().unwrap_or_else(PoisonError::into_inner) = None;
        copy.begin_named_group(name);
    }

    fn begin_group(&self) {
        let mut copy = self.read_copy();
        *self.view.lock().unwrap_or_else(PoisonError::into_inner) = None;
        copy.begin_group();
    }

    fn end_group(&self) {
        self.read_copy().end_group();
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

#[cfg(test)]
mod tests;
