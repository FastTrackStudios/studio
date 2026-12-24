//! A rig as it's edited: what its pages, its agents and its macros change.
//! The library's file changes when it's saved; until then the changes are
//! kept in Signal's home beside it (`open/<rig>.json`), so quitting or
//! closing the tab loses none, and they come back with the rig.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use signal_performance::{Profile, ProfileDocument, RigError};

/// The folder in Signal's home the changes not saved are kept in.
pub(super) const OPEN: &str = "open";

/// How long an edit waits for the next before it's written: a knob turning
/// is one write, not a hundred.
const SETTLES: Duration = Duration::from_millis(300);

/// A working copy's file.
#[derive(Serialize, Deserialize)]
struct Kept {
    /// It has changes the library hasn't (else: only where it was playing).
    unsaved: bool,
    profile: Profile,
}

/// A rig as it's edited.
pub(super) struct WorkingCopy {
    /// Its file in the library.
    library: PathBuf,
    /// Its file while it's open; none for one a song brought, whose
    /// profile is the song's session's.
    kept: Option<PathBuf>,
    now: RefCell<Profile>,
    /// As it was last saved, or read.
    saved: RefCell<Profile>,
    unsaved: Cell<bool>,
    /// Since when it has edits its file hasn't.
    edited: Cell<Option<Instant>>,
    /// Edited since [`WorkingCopy::take_changed`] last looked.
    changed: Cell<bool>,
}

impl WorkingCopy {
    /// Rig `name` of the library under `home` (its starter, when there's
    /// none), with the changes made to it and not saved.
    pub fn open(home: &Path, name: &str) -> Self {
        let library = signal_performance_store::profile_path_in(home, name);
        let saved =
            signal_performance_store::load_profile(&library).unwrap_or_else(|_| signal_performance_store::starter_named(home, name));
        let kept = home.join(OPEN).join(format!("{name}.json"));
        let was = std::fs::read(&kept)
            .ok()
            .and_then(|text| match serde_json::from_slice::<Kept>(&text) {
                Ok(was) if was.profile.validate().is_ok() => Some(was),
                Ok(_) => None,
                Err(why) => {
                    tracing::warn!(path = %kept.display(), %why, "signal: a rig's unsaved changes don't read");
                    None
                }
            });
        let now = match was {
            Some(was) if was.unsaved => was.profile,
            Some(was) => playing_as(&saved, &was.profile),
            None => saved.clone(),
        };
        let unsaved = !same_rig(&now, &saved);
        Self {
            library,
            kept: Some(kept),
            now: RefCell::new(now),
            saved: RefCell::new(saved),
            unsaved: Cell::new(unsaved),
            edited: Cell::default(),
            changed: Cell::default(),
        }
    }

    /// The rig a song brought in its session.
    pub fn of_song(home: &Path, profile: Profile) -> Self {
        Self {
            library: signal_performance_store::profile_path_in(home, &profile.name),
            kept: None,
            now: RefCell::new(profile.clone()),
            saved: RefCell::new(profile),
            unsaved: Cell::default(),
            edited: Cell::default(),
            changed: Cell::default(),
        }
    }

    pub fn now(&self) -> Profile {
        self.now.borrow().clone()
    }

    pub fn with<T>(&self, read: impl FnOnce(&Profile) -> T) -> T {
        read(&self.now.borrow())
    }

    /// Whether it has changes the library hasn't.
    pub fn has_changes(&self) -> bool {
        self.unsaved.get()
    }

    /// Whether it's the library's, not one a song brought.
    pub fn is_librarys(&self) -> bool {
        self.kept.is_some()
    }

    /// Whether it was opened on `profile` (a song's), whatever was changed
    /// since.
    pub fn opened_on(&self, profile: &Profile) -> bool {
        same_rig(&self.saved.borrow(), profile)
    }

    /// The library's file is `profile` now: written by who edited it there.
    pub fn saved_as(&self, profile: &Profile) {
        self.now.replace(profile.clone());
        self.saved.replace(profile.clone());
        self.unsaved.set(false);
        self.edited.set(Some(Instant::now()));
    }

    /// The changes kept at `kept`, the rig called `name`.
    pub fn named(kept: &Path, name: &str) -> std::io::Result<impl Serialize + use<>> {
        let mut kept: Kept = serde_json::from_slice(&std::fs::read(kept)?)?;
        name.clone_into(&mut kept.profile.name);
        Ok(kept)
    }

    /// Whether it was edited since this last looked.
    pub fn take_changed(&self) -> bool {
        self.changed.take()
    }

    /// Write what was edited now.
    pub fn flush(&self) {
        if self.edited.get().is_some() {
            self.write();
        }
    }

    /// Write what was edited, once it has settled.
    pub fn settle(&self) {
        if self.edited.get().is_some_and(|since| since.elapsed() >= SETTLES) {
            self.write();
        }
    }

    fn write(&self) {
        self.edited.set(None);
        let Some(path) = &self.kept else { return };
        let kept = Kept {
            unsaved: self.unsaved.get(),
            profile: self.now(),
        };
        if let Err(why) = write_whole(path, &kept) {
            tracing::warn!(path = %path.display(), %why, "signal: a rig's changes weren't kept");
        }
    }
}

impl Drop for WorkingCopy {
    fn drop(&mut self) {
        self.flush();
    }
}

impl ProfileDocument for WorkingCopy {
    fn profile(&self) -> Option<Profile> {
        Some(self.now())
    }

    fn edit(&self, profile: &Profile) -> Result<(), RigError> {
        self.now.replace(profile.clone());
        self.unsaved.set(!same_rig(profile, &self.saved.borrow()));
        self.changed.set(true);
        if self.edited.get().is_none() {
            self.edited.set(Some(Instant::now()));
        }
        Ok(())
    }

    fn unsaved(&self) -> Option<bool> {
        Some(self.unsaved.get())
    }

    fn save(&self) -> Result<bool, RigError> {
        let now = self.now();
        signal_performance_store::save_profile(&self.library, &now).map_err(|why| RigError::Refused { why: why.to_string() })?;
        self.saved.replace(now);
        self.unsaved.set(false);
        self.write();
        Ok(true)
    }
}

/// `value` as `path`, whole or not at all.
pub(super) fn write_whole(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    std::fs::write(&part, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(&part, path)
}

/// `profile` on the patches `was` was on, those it has.
fn playing_as(profile: &Profile, was: &Profile) -> Profile {
    let mut profile = profile.clone();
    for stack in &mut profile.stacks {
        if let Some(before) = was.stacks.iter().find(|before| before.id == stack.id)
            && let Some(patch) = before.patches.get(before.playing_patch)
            && let Some(at) = stack.patches.iter().position(|each| each.id == patch.id)
        {
            stack.playing_patch = at;
        }
    }
    if profile
        .stacks
        .iter()
        .any(|stack| stack.id == was.playing.stack && stack.patches.iter().any(|patch| patch.id == was.playing.patch))
    {
        profile.playing = was.playing.clone();
    }
    profile
}

/// Whether two profiles are one rig, whatever patch each is on.
pub(super) fn same_rig(a: &Profile, b: &Profile) -> bool {
    a == b || playing_as(a, b) == *b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> tempfile::TempDir {
        let home = tempfile::tempdir().expect("a folder");
        let guitar = signal_performance_store::starter_named(home.path(), "Worship Guitar");
        signal_performance_store::save_profile(signal_performance_store::profile_path_in(home.path(), "Worship Guitar"), &guitar)
            .expect("saved");
        home
    }

    fn library(home: &Path) -> Profile {
        signal_performance_store::load_profile(signal_performance_store::profile_path_in(home, "Worship Guitar")).expect("the library's")
    }

    fn slower(copy: &WorkingCopy) -> Profile {
        let mut profile = copy.now();
        profile.tempo_bpm = 61.0;
        profile
    }

    #[test]
    fn an_edit_leaves_the_library_and_comes_back() {
        let home = home();
        let copy = WorkingCopy::open(home.path(), "Worship Guitar");
        assert!(!copy.has_changes());
        let edited = slower(&copy);
        copy.edit(&edited).expect("edited");
        assert!(copy.has_changes());
        drop(copy);
        assert_ne!(library(home.path()).tempo_bpm, 61.0, "the library's is as it was");
        let again = WorkingCopy::open(home.path(), "Worship Guitar");
        assert_eq!(again.now(), edited);
        assert!(again.has_changes());
    }

    #[test]
    fn saving_writes_the_library() {
        let home = home();
        let copy = WorkingCopy::open(home.path(), "Worship Guitar");
        copy.edit(&slower(&copy)).expect("edited");
        assert!(copy.save().expect("saved"));
        assert!(!copy.has_changes());
        assert_eq!(library(home.path()).tempo_bpm, 61.0);
        drop(copy);
        assert!(!WorkingCopy::open(home.path(), "Worship Guitar").has_changes());
    }

    #[test]
    fn an_edit_put_back_is_no_change() {
        let home = home();
        let copy = WorkingCopy::open(home.path(), "Worship Guitar");
        let before = copy.now();
        copy.edit(&slower(&copy)).expect("edited");
        copy.edit(&before).expect("undone");
        assert!(!copy.has_changes());
    }

    #[test]
    fn the_patch_played_is_kept_and_is_no_change() {
        let home = home();
        let copy = WorkingCopy::open(home.path(), "Worship Guitar");
        let mut profile = copy.now();
        let stack = profile
            .stacks
            .iter_mut()
            .find(|stack| stack.patches.len() > 1)
            .expect("a stack of several patches");
        stack.playing_patch = 1;
        profile.playing = signal_performance::Playing {
            stack: stack.id.clone(),
            patch: stack.patches[1].id.clone(),
        };
        copy.edit(&profile).expect("edited");
        assert!(!copy.has_changes(), "playing is no edit");
        drop(copy);
        // The library's changed under it: its sounds, on the patch played.
        let mut newer = library(home.path());
        newer.tempo_bpm = 99.0;
        signal_performance_store::save_profile(signal_performance_store::profile_path_in(home.path(), "Worship Guitar"), &newer)
            .expect("saved");
        let again = WorkingCopy::open(home.path(), "Worship Guitar").now();
        assert_eq!(again.playing, profile.playing);
        assert_eq!(again.tempo_bpm, 99.0);
    }
}
