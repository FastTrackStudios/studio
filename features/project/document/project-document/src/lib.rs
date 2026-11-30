//! The project as a shared document, in memory: one person's copy, its
//! changes as bytes to send to every other copy. The document itself (its
//! layout in Loro, an action stored as the difference it makes, undo per
//! copy) is `loro-project`'s, so a copy kept on disk (`session-history`)
//! is the same document.

use std::sync::{Mutex, MutexGuard, PoisonError};

use loro_project::LoroProject;
use project::{ProjectAction, ProjectError, ProjectState};
use sync::{SyncError, Update, Version};
use track::{TrackAction, TrackError, Tracks};

/// Something that wants to know the project changed: the engine.
type Follower = Box<dyn Fn(&ProjectState) + Send + Sync>;

/// One person's copy of the project.
pub struct ProjectDocument {
    inner: Mutex<LoroProject>,
    followers: Mutex<Vec<Follower>>,
}

impl ProjectDocument {
    /// A new, empty copy. `peer` is different on every device and for every person.
    pub fn new(peer: u64) -> ProjectDocument {
        ProjectDocument {
            inner: Mutex::new(LoroProject::new(peer)),
            followers: Mutex::new(Vec::new()),
        }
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
        self.copy().state()
    }

    /// Run actions as one step. Returns the bytes of the change, to send
    /// to every other copy. Undo and redo are steps of their own; in a
    /// batch with other actions they're refused as nothing to undo.
    pub fn execute_all(&self, actions: &[ProjectAction]) -> Result<Vec<u8>, ProjectError> {
        let change = self.copy().execute_all(actions)?;
        self.changed();
        Ok(change)
    }

    /// Take in changes from other copies, as one batch.
    pub fn import_all(&self, changes: &[Vec<u8>]) {
        if let Err(error) = self.copy().import_all(changes) {
            // Bytes that aren't changes (corrupt, or not ours) are dropped.
            debug_assert!(false, "import failed: {error}");
        }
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
        let taken = self.copy().receive(&changes);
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
