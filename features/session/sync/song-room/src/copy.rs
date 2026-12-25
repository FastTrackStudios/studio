//! The song's copy in this device's memory, which may be put in place of
//! another when the room's history turns out to be another one.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard};

use item::KindValue;
use project::{Latest, Project, ProjectAction, ProjectError, ProjectRef, ProjectState};
use session_chart::together;
use sync::{SharedDocument, SharedDocumentRef, SyncError, Update, Version};

use crate::{Again, number};

/// One copy of a song: an empty one is made for each history.
#[derive(Clone)]
pub struct Copy {
    pub project: ProjectRef,
    pub shared: SharedDocumentRef,
    /// Whether it holds all that a copy at the version given does.
    pub includes: Arc<dyn Fn(&Version) -> bool + Send + Sync>,
    /// All that was ever done on it, as text that is the same wherever the
    /// same was done.
    pub history: Arc<dyn Fn() -> String + Send + Sync>,
}

/// Makes an empty copy for the author numbered so, never the same twice but
/// for a [`seed`].
pub type Make = Arc<dyn Fn(u64) -> Copy + Send + Sync>;

/// A history's beginning: what a version of the file says, as a change.
#[derive(Debug, Clone)]
pub struct Seed {
    /// Its name: another text, or a build that writes it another way, has
    /// another. Two of one name are one history, whatever their bytes.
    pub tag: u64,
    pub change: Vec<Update>,
}

/// Why a file's song has no history.
#[derive(Debug, thiserror::Error)]
pub enum Unopened {
    #[error(transparent)]
    Text(#[from] session_text::TextError),
    #[error(transparent)]
    Refused(#[from] ProjectError),
    #[error(transparent)]
    Sync(#[from] SyncError),
}

/// The beginning of `file`'s history, the same on every device.
///
/// Its author is a number of the change itself, made once to be counted and
/// then again under it: two builds that write one text differently are two
/// authors, never one who did two different things.
///
/// # Errors
/// The document refuses what the file holds.
pub fn seed(make: &(dyn Fn(u64) -> Copy + Send + Sync), file: &ProjectState) -> Result<Seed, Unopened> {
    let actions = session_text::import(&session_text::to_text(&begun(file).0), &ProjectState::default())?;
    let made = |author: u64| -> Result<Copy, Unopened> {
        let copy = make(author);
        if !actions.is_empty() {
            copy.project.execute_all(actions.clone())?;
        }
        Ok(copy)
    };
    // Never an author Loro keeps for itself (its largest).
    let tag = number(&(made(1)?.history)()) & (u64::MAX >> 1);
    let change = made(tag)?.shared.updates_since(Version::NOTHING)?.into_iter().collect();
    Ok(Seed { tag, change })
}

/// Why a copy wasn't put in place of ours.
#[derive(Debug, thiserror::Error)]
pub enum Stays {
    #[error("the same thing was changed in both")]
    Overlap,
    #[error("the other copy doesn't read: {0}")]
    Unread(SyncError),
    #[error("our changes were refused on it: {0}")]
    Refused(ProjectError),
}

/// The song as this device has it: a `Project` to edit, a `SharedDocument` to
/// share, whichever copy it is.
pub struct Song {
    make: Make,
    copy: RwLock<Copy>,
    /// Counts the authors we have been: each copy's is new, so none does two
    /// different things.
    authors: AtomicU64,
    moved: AtomicU64,
    form: Option<Form>,
    /// What was last laid again, and from what.
    laid: Mutex<Option<(ProjectState, ProjectState)>>,
}

/// The chart's text as the file had it. The copy has it in the form every edit
/// leaves it in, so that two who edit first at once don't both rewrite it.
struct Form {
    uniform: String,
    file: String,
}

/// `file` as a history begins with it, and its chart's text in its own form.
fn begun(file: &ProjectState) -> (ProjectState, Option<Form>) {
    let form = chart_text(file)
        .zip(together::written(file))
        .map(|(file, uniform)| Form { uniform, file });
    match form.filter(|form| form.uniform != form.file) {
        Some(form) => (together::kept_as(file, &form.file, &form.uniform), Some(form)),
        None => (file.clone(), None),
    }
}

fn is_merged(song: &ProjectState) -> bool {
    song.items
        .all()
        .iter()
        .any(|item| item.data.contains_key(midi_conventions::chart::MERGED))
}

fn chart_text(song: &ProjectState) -> Option<String> {
    match chart_editing::chart_item(song)?.data.get(midi_conventions::chart::SOURCE)? {
        KindValue::Text(text) => Some(text.clone()),
        _ => None,
    }
}

impl Song {
    pub(crate) fn new(make: Make, first: u64, file: &ProjectState, seed: &Seed) -> Result<Song, Unopened> {
        let copy = make(first);
        copy.shared.receive(seed.change.clone())?;
        Ok(Song {
            make,
            copy: RwLock::new(copy),
            authors: AtomicU64::new(first),
            moved: AtomicU64::new(0),
            form: begun(file).1,
            laid: Mutex::new(None),
        })
    }

    /// What makes `song`, the copy's own, the song that's shown, when its chart
    /// was laid again.
    fn laying(&self, song: &ProjectState) -> Vec<ProjectAction> {
        if !is_merged(song) {
            return Vec::new();
        }
        let shown = self.shown(song.clone());
        session_text::import(&session_text::to_text(&shown), song).unwrap_or_default()
    }

    /// The copy's song as everyone sees it: a chart two people changed at once
    /// laid from the text that holds both changes, one nobody has changed in
    /// the file's own form.
    fn shown(&self, song: ProjectState) -> ProjectState {
        let song = if is_merged(&song) {
            let mut laid = self.laid.lock().unwrap_or_else(PoisonError::into_inner);
            match &*laid {
                Some((from, to)) if *from == song => to.clone(),
                _ => {
                    let to = together::settled(&song).unwrap_or_else(|| song.clone());
                    *laid = Some((song, to.clone()));
                    to
                }
            }
        } else {
            song
        };
        match &self.form {
            Some(form) if chart_text(&song).is_some_and(|text| text == form.uniform) => together::kept_as(&song, &form.uniform, &form.file),
            _ => song,
        }
    }

    fn copy(&self) -> RwLockReadGuard<'_, Copy> {
        self.copy.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// How often another copy was put in place of ours.
    #[must_use]
    pub fn moved(&self) -> u64 {
        self.moved.load(Ordering::Acquire)
    }

    /// Whether we have all that a copy at `version` has.
    #[must_use]
    pub fn includes(&self, version: &Version) -> bool {
        (self.copy().includes)(version)
    }

    /// The copy `whole` is put in place of ours, with what ours changed since
    /// `base` done again on it, as one step. Not a change is made here meanwhile.
    pub(crate) fn move_to(&self, whole: &[u8], base: &ProjectState, again: Again) -> Result<(), Stays> {
        let mut copy = self.copy.write().unwrap_or_else(PoisonError::into_inner);
        let author = self.authors.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        let theirs = (self.make)(author);
        theirs.shared.receive(vec![Update(whole.to_vec())]).map_err(Stays::Unread)?;
        let (mine, at) = (self.shown(copy.project.state()), self.shown(theirs.project.state()));
        let same = |a: &ProjectState, b: &ProjectState| session_text::to_text(a) == session_text::to_text(b);
        if !same(&mine, base) && !same(&mine, &at) {
            let actions = again(base, &mine, &at).ok_or(Stays::Overlap)?;
            if !actions.is_empty() {
                theirs.project.execute_all(actions).map_err(Stays::Refused)?;
            }
        }
        *copy = theirs;
        self.moved.fetch_add(1, Ordering::Release);
        Ok(())
    }
}

impl Project for Song {
    fn execute(&self, action: ProjectAction) -> Result<(), ProjectError> {
        self.execute_all(vec![action])
    }

    fn execute_all(&self, actions: Vec<ProjectAction>) -> Result<(), ProjectError> {
        let copy = self.copy();
        // Made for the song as it's shown: a chart laid again goes in with them.
        let mut all = match actions.iter().any(|action| matches!(action, ProjectAction::History(_))) {
            true => Vec::new(),
            false => self.laying(&copy.project.state()),
        };
        all.extend(actions);
        match <[ProjectAction; 1]>::try_from(all) {
            Ok([one]) => copy.project.execute(one),
            Err(all) => copy.project.execute_all(all),
        }
    }

    fn state(&self) -> ProjectState {
        self.shown(self.copy().project.state())
    }

    fn latest(&self) -> Latest {
        let latest = self.copy().project.latest();
        Latest {
            project: self.shown(latest.project),
            ..latest
        }
    }

    fn begin_group(&self) {
        self.copy().project.begin_group();
    }

    fn end_group(&self) {
        self.copy().project.end_group();
    }
}

impl SharedDocument for Song {
    fn version(&self) -> Version {
        self.copy().shared.version()
    }

    fn updates_since(&self, theirs: Version) -> Result<Option<Update>, SyncError> {
        self.copy().shared.updates_since(theirs)
    }

    fn receive(&self, updates: Vec<Update>) -> Result<(), SyncError> {
        self.copy().shared.receive(updates)
    }

    fn put_back(&self) -> Option<Update> {
        self.copy().shared.put_back()
    }
}
