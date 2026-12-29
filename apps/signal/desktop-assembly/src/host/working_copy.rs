//! A rig as it's edited: what its pages, its agents and its macros change.
//! The library's file changes when it's saved; until then the changes are
//! kept in Signal's home beside it (`open/<rig>.json`), so quitting or
//! closing the tab loses none, and they come back with the rig. So are the
//! changes to a rig a song brought (`open/songs/`), until that song brings
//! it again; saved, it's a rig of the library's, under a name of its own.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use signal_performance::{Profile, ProfileDocument, RigError, free_name};
use signal_performance_store::Places;

/// The folder in Signal's home the changes not saved are kept in.
pub(super) const OPEN: &str = "open";
/// In it, those of the rigs songs brought.
const SONGS: &str = "songs";

/// How long an edit waits for the next before it's written: a knob turning
/// is one write, not a hundred.
const SETTLES: Duration = Duration::from_millis(300);
/// How long after a write that failed it's tried again.
const TRIES_AGAIN: Duration = Duration::from_secs(5);

/// A working copy's file.
#[derive(Serialize, Deserialize)]
struct Kept {
    /// It has changes the library hasn't (else: only where it was playing).
    unsaved: bool,
    profile: Profile,
    /// What the library had when the changes were begun.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<Profile>,
}

/// A rig as it's edited.
pub(super) struct WorkingCopy {
    /// Signal's home, where the library is.
    home: PathBuf,
    /// Its file's name in the library (`profiles/<name>.json`); none for one
    /// a song brought.
    file: RefCell<Option<String>>,
    /// As the song that brought it has it.
    song: Option<Profile>,
    /// Its file while it's open.
    kept: RefCell<PathBuf>,
    /// A song's, saved to the library since [`WorkingCopy::take_joined`]
    /// last looked.
    joined: Cell<bool>,
    now: RefCell<Profile>,
    /// As it was last saved, or read.
    saved: RefCell<Profile>,
    /// The library's file the changes were made to, when it's another by
    /// now (another machine's, synced while this was closed).
    base: RefCell<Option<Profile>>,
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
        let read = signal_performance_store::load_profile(&library).unwrap_or_else(|_| signal_performance_store::starter_named(home, name));
        // A file copied by hand still says the other's name.
        let said = read.name.clone();
        let its = |mut profile: Profile| {
            if profile.name == said {
                name.clone_into(&mut profile.name);
            }
            filled(profile)
        };
        let saved = its(read);
        let kept = home.join(OPEN).join(format!("{name}.json"));
        let mut base = None;
        let now = match read_kept(&kept, home) {
            Some(was) if was.unsaved => {
                base = was.base.map(its).filter(|base| !same_rig(base, &saved));
                its(was.profile)
            }
            Some(was) => playing_as(&saved, &was.profile),
            None => saved.clone(),
        };
        let unsaved = !same_rig(&now, &saved);
        Self {
            home: home.to_owned(),
            file: RefCell::new(Some(name.to_owned())),
            song: None,
            kept: RefCell::new(kept),
            joined: Cell::default(),
            now: RefCell::new(now),
            saved: RefCell::new(saved),
            base: RefCell::new(base),
            unsaved: Cell::new(unsaved),
            edited: Cell::default(),
            changed: Cell::default(),
        }
    }

    /// The rig a song brought in its session, with the changes made to it
    /// and not saved.
    pub fn of_song(home: &Path, profile: Profile) -> Self {
        let kept = home.join(OPEN).join(SONGS).join(format!("{:016x}.json", mark(&profile)));
        // Its captures where they are on this machine: the song was saved on
        // another, maybe.
        let here = filled(placed(profile.clone(), home, Places::resolve));
        let now = read_kept(&kept, home).map_or_else(|| here.clone(), |was| filled(was.profile));
        Self {
            home: home.to_owned(),
            file: RefCell::default(),
            song: Some(profile),
            kept: RefCell::new(kept),
            joined: Cell::default(),
            unsaved: Cell::new(!same_rig(&now, &here)),
            now: RefCell::new(now),
            saved: RefCell::new(here),
            base: RefCell::default(),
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
        self.file.borrow().is_some()
    }

    /// What the library has it as; one a song brought, what it's called.
    pub fn name(&self) -> String {
        self.file
            .borrow()
            .clone()
            .unwrap_or_else(|| self.with(|profile| profile.name.clone()))
    }

    /// What the library's rig was renamed to on its pages, its file not
    /// yet.
    pub fn renamed(&self) -> Option<String> {
        let name = self.with(|profile| profile.name.clone());
        (self.is_librarys() && name != self.saved.borrow().name).then_some(name)
    }

    /// A rename on its pages that can't be: called as it was.
    pub fn keep_name(&self) {
        self.now.borrow_mut().name.clone_from(&self.saved.borrow().name);
        self.edited.set(Some(Instant::now()));
    }

    /// Whether a song's rig joined the library since this last looked.
    pub fn take_joined(&self) -> bool {
        self.joined.take()
    }

    /// Whether it was opened on `profile` (a song's), whatever was changed
    /// since.
    pub fn opened_on(&self, profile: &Profile) -> bool {
        match &self.song {
            Some(song) => same_rig(song, profile),
            // The library's is filled in, its files found here, as it's opened.
            None => same_rig(&self.saved.borrow(), &filled(placed(profile.clone(), &self.home, Places::resolve))),
        }
    }

    /// The library's file is `profile` now: written by who edited it there.
    pub fn saved_as(&self, profile: &Profile) {
        self.now.replace(profile.clone());
        self.saved.replace(profile.clone());
        self.base.replace(None);
        self.unsaved.set(false);
        self.edited.set(Some(Instant::now()));
    }

    /// The changes kept at `kept`, the rig called `name`.
    pub fn named(kept: &Path, name: &str) -> std::io::Result<impl Serialize + use<>> {
        let mut kept: Kept = serde_json::from_slice(&std::fs::read(kept)?)?;
        name.clone_into(&mut kept.profile.name);
        if let Some(base) = &mut kept.base {
            name.clone_into(&mut base.name);
        }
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

    /// Write it. What couldn't be written still has to be, and is tried
    /// again in a while.
    fn write(&self) {
        self.edited.set(None);
        let path = &*self.kept.borrow();
        let kept = Kept {
            unsaved: self.unsaved.get(),
            profile: placed(self.now(), &self.home, Places::portable),
            base: (self.unsaved.get() && self.is_librarys()).then(|| {
                let base = self.base.borrow().clone();
                placed(base.unwrap_or_else(|| self.saved.borrow().clone()), &self.home, Places::portable)
            }),
        };
        // A song's rig as the song has it: nothing to keep.
        let written = if kept.unsaved || self.is_librarys() {
            write_whole(path, &kept)
        } else {
            gone(path)
        };
        if let Err(why) = written {
            tracing::warn!(path = %path.display(), %why, "signal: a rig's changes weren't kept");
            self.edited.set(Some(Instant::now() + TRIES_AGAIN));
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
        let mut profile = profile.clone();
        // Pages opened before it joined the library call it as the song does.
        if self.joined.get() && self.song.as_ref().is_some_and(|song| song.name == profile.name) {
            profile.name = self.name();
        }
        self.unsaved.set(!same_rig(&profile, &self.saved.borrow()));
        self.now.replace(profile);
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
        let mut now = self.now();
        let joins = !self.is_librarys();
        if joins {
            // The library's rig of that name is another's.
            let taken = super::library::names(&self.home);
            now.name = free_name(&now.name, &taken.iter().map(String::as_str).collect::<Vec<_>>());
        }
        let file = if joins { now.name.clone() } else { self.name() };
        let path = signal_performance_store::profile_path_in(&self.home, &file);
        // One there that doesn't read isn't what the tab shows: another
        // Signal's, or a damaged one, it's kept beside this.
        signal_performance_store::set_unread_aside(&path).map_err(|why| RigError::Refused {
            why: format!("{} doesn't read, and couldn't be kept: {why}", path.display()),
        })?;
        // Saved by another window since this one opened it: that one's kept
        // beside this.
        let there = signal_performance_store::load_profile(&path).ok();
        let base = self.base.borrow().clone().unwrap_or_else(|| self.saved.borrow().clone());
        // Their sounds: a file copied by hand says another's name, and an
        // old one hasn't what's filled in as it's opened.
        let sounds = |profile: &Profile| {
            let mut profile = filled(profile.clone());
            profile.name.clone_from(&now.name);
            profile
        };
        if there.is_some_and(|there| !same_rig(&sounds(&there), &sounds(&base)) && !same_rig(&sounds(&there), &sounds(&now))) {
            let kept = signal_performance_store::backup(&path);
            std::fs::copy(&path, &kept).map_err(|why| RigError::Refused {
                why: format!("{} was changed elsewhere, and couldn't be kept: {why}", path.display()),
            })?;
            tracing::warn!(kept = %kept.display(), "signal: a rig saved over another window's save, which is kept");
        }
        signal_performance_store::save_profile(path, &now).map_err(|why| RigError::Refused { why: why.to_string() })?;
        self.now.replace(now.clone());
        self.saved.replace(now);
        self.base.replace(None);
        self.unsaved.set(false);
        if joins {
            let kept = self.home.join(OPEN).join(format!("{file}.json"));
            self.file.replace(Some(file));
            self.joined.set(true);
            if let Err(why) = gone(&self.kept.replace(kept)) {
                tracing::warn!(%why, "signal: a song's rig saved comes back with its changes");
            }
        }
        self.write();
        Ok(true)
    }
}

/// `profile` with what an earlier build's lacks filled in
/// ([`Profile::fill_in`]); the knobs a patch has stay as they are.
fn filled(mut profile: Profile) -> Profile {
    let patches = |profile: &mut Profile, each: &mut dyn FnMut(&mut signal_performance::Patch)| {
        profile.stacks.iter_mut().flat_map(|stack| &mut stack.patches).for_each(each);
    };
    let mut had = Vec::new();
    patches(&mut profile, &mut |patch| had.push(patch.chain.macros.clone()));
    profile.fill_in();
    let mut had = had.into_iter();
    patches(&mut profile, &mut |patch| {
        if let Some(macros) = had.next().filter(|macros| !macros.is_empty()) {
            patch.chain.macros = macros;
        }
    });
    profile
}

/// `profile` with the files it names as `named` says: by Signal's home where
/// they're under it when it's written, on this machine when it's read, as
/// the library's rigs are. The home can be another at the next launch (a
/// backup put back, a phone's app updated).
fn placed(mut profile: Profile, home: &Path, named: fn(&Places, &str) -> String) -> Profile {
    Places::with_home(home.to_owned()).map_profile(&mut profile, named);
    profile
}

/// The working copy kept at `path`, if it reads.
fn read_kept(path: &Path, home: &Path) -> Option<Kept> {
    let text = std::fs::read(path).ok()?;
    let read = serde_json::from_slice::<Kept>(&text).map_err(|why| why.to_string());
    match read.and_then(|was| was.profile.validate().map(|_| was).map_err(|why| why.to_string())) {
        Ok(was) => Some(Kept {
            profile: placed(was.profile, home, Places::resolve),
            base: was.base.map(|base| placed(base, home, Places::resolve)),
            ..was
        }),
        Err(why) => {
            // The next edit is written there.
            let aside = signal_performance_store::aside(path);
            let kept = std::fs::rename(path, &aside);
            tracing::error!(path = %path.display(), aside = %aside.display(), ?kept, %why, "signal: a rig's unsaved changes don't read; set aside");
            None
        }
    }
}

/// No file at `path`.
fn gone(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(why),
        _ => Ok(()),
    }
}

/// What a song's rig is known by, whatever patch it's on (FNV-1a).
fn mark(profile: &Profile) -> u64 {
    let mut profile = profile.clone();
    for stack in &mut profile.stacks {
        stack.playing_patch = 0;
    }
    if let Some((stack, patch)) = profile.stacks.first().and_then(|stack| Some((stack, stack.patches.first()?))) {
        profile.playing = signal_performance::Playing {
            stack: stack.id.clone(),
            patch: patch.id.clone(),
        };
    }
    serde_json::to_vec(&profile)
        .unwrap_or_default()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |mark, byte| {
            (mark ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        })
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

    /// Signal's home is another folder at the next launch: a rig edited and
    /// not saved still finds its captures.
    #[test]
    fn unsaved_edits_find_their_captures_in_a_home_that_moved() {
        let parent = tempfile::tempdir().expect("a folder");
        let (was, is) = (parent.path().join("was"), parent.path().join("is"));
        let copy = WorkingCopy::open(&was, "Worship Guitar");
        let mut edited = slower(&copy);
        let mut amp = signal::Block::signal("captured", "nam");
        amp.state = Some(was.join("captures/Klon.nam").display().to_string());
        edited.stacks[0].patches[0].chain.lanes[0].blocks.push(amp);
        copy.edit(&edited).expect("edited");
        drop(copy);
        std::fs::rename(&was, &is).expect("moved");
        let now = WorkingCopy::open(&is, "Worship Guitar").now();
        let amp = now.stacks[0].patches[0].chain.lanes[0].blocks.last().expect("the amp");
        assert_eq!(amp.state, Some(is.join("captures/Klon.nam").display().to_string()));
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

    /// The patch playing deleted on this machine and, before the phone hears
    /// of it, the next one there: what's kept plays the one that's left.
    #[test]
    fn patches_deleted_on_both_sides_leave_a_rig_that_plays() {
        let home = home();
        let copy = WorkingCopy::open(home.path(), "Worship Guitar");
        let mut was = copy.now();
        let stack = was.stacks[0].id.clone();
        was.stacks[0].patches.truncate(3);
        let on = |profile: &mut Profile, patch: usize| {
            profile.playing = signal_performance::Playing {
                stack: stack.clone(),
                patch: profile.stacks[0].patches[patch].id.clone(),
            };
        };
        on(&mut was, 0);
        let (mut here, mut there) = (was.clone(), was.clone());
        here.stacks[0].patches.remove(0);
        on(&mut here, 0);
        there.stacks[0].patches.remove(1);
        copy.edit(&here).expect("edited");
        let left = was.stacks[0].patches[2].id.clone();
        super::super::keep_edits(
            &copy,
            vec![signal_rig_link::Command::KeepProfile {
                was: Box::new(was),
                now: Box::new(there),
            }],
        );
        let kept = copy.now();
        kept.validate().expect("a whole rig");
        assert_eq!(kept.playing.patch, left);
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

    /// Edited and closed, the library's file changed meanwhile (synced from
    /// another machine): saved here, that one is kept beside.
    #[test]
    fn saving_over_a_file_that_came_while_it_was_closed_keeps_that() {
        let home = home();
        let copy = WorkingCopy::open(home.path(), "Worship Guitar");
        copy.save().expect("saved");
        copy.edit(&slower(&copy)).expect("edited");
        drop(copy);
        let mut other = library(home.path());
        other.tempo_bpm = 99.0;
        let path = signal_performance_store::profile_path_in(home.path(), "Worship Guitar");
        signal_performance_store::save_profile(&path, &other).expect("synced");
        for _ in 0..2 {
            // Closed and opened again before it's saved: still.
            let copy = WorkingCopy::open(home.path(), "Worship Guitar");
            copy.edit(&copy.now()).expect("edited");
        }
        WorkingCopy::open(home.path(), "Worship Guitar").save().expect("saved");
        assert_eq!(library(home.path()).tempo_bpm, 61.0);
        let kept = std::fs::read_dir(path.parent().expect("its folder"))
            .expect("the folder")
            .filter_map(Result::ok)
            .find(|entry| entry.file_name().to_string_lossy().contains(".bak-"))
            .expect("the other kept");
        let kept: Profile = serde_json::from_slice(&std::fs::read(kept.path()).expect("read")).expect("a profile");
        assert_eq!(kept.tempo_bpm, 99.0);
    }

    /// A rig of an early build (a gate with no threshold, no knobs), and a
    /// file copied by hand (the other's name in it).
    #[test]
    fn an_old_or_copied_file_opens_whole_and_as_itself() {
        let home = home();
        let mut old = signal_performance_store::starter_named(home.path(), "Worship Guitar");
        let patch = &mut old.stacks[0].patches[0];
        patch.chain.macros.clear();
        for block in patch.chain.lanes.iter_mut().flat_map(|lane| &mut lane.blocks) {
            block.params.remove("threshold");
        }
        let path = signal_performance_store::profile_path_in(home.path(), "Worship Guitar copy");
        signal_performance_store::save_profile(&path, &old).expect("saved");
        let copy = WorkingCopy::open(home.path(), "Worship Guitar copy");
        assert!(!copy.has_changes());
        assert_eq!(copy.renamed(), None);
        let now = copy.now();
        assert_eq!(now.name, "Worship Guitar copy");
        let chain = &now.stacks[0].patches[0].chain;
        assert!(!chain.macros.is_empty());
        let gates = chain.lanes.iter().flat_map(|lane| &lane.blocks).filter(|block| block.id == "gate");
        assert!(gates.clone().count() > 0);
        assert!(gates.clone().all(|gate| gate.params["threshold"] < -40.0));
    }

    fn aside(folder: &Path) -> Vec<Vec<u8>> {
        std::fs::read_dir(folder)
            .expect("the folder")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".bad-"))
            .map(|entry| std::fs::read(entry.path()).expect("read"))
            .collect()
    }

    #[test]
    fn a_rig_or_its_changes_that_dont_read_are_kept_when_it_is_edited_and_saved() {
        let home = home();
        let library = signal_performance_store::profile_path_in(home.path(), "Worship Guitar");
        let open = home.path().join(OPEN);
        std::fs::create_dir_all(&open).expect("a folder");
        std::fs::write(&library, "{the rig").expect("written");
        std::fs::write(open.join("Worship Guitar.json"), "{its changes").expect("written");
        let copy = WorkingCopy::open(home.path(), "Worship Guitar");
        copy.edit(&slower(&copy)).expect("edited");
        copy.flush();
        assert_eq!(aside(&open), [b"{its changes".to_vec()]);
        copy.save().expect("saved");
        assert_eq!(aside(library.parent().expect("its folder")), [b"{the rig".to_vec()]);
        assert_eq!(signal_performance_store::load_profile(&library).expect("reads").tempo_bpm, 61.0);
        copy.save().expect("saved again");
        assert_eq!(
            aside(library.parent().expect("its folder")).len(),
            1,
            "one that reads is saved over"
        );
    }

    #[test]
    fn changes_that_couldnt_be_written_are_written_later() {
        let home = home();
        // A file where the folder should be: nothing can be written in it.
        std::fs::write(home.path().join(OPEN), "").expect("written");
        let copy = WorkingCopy::open(home.path(), "Worship Guitar");
        copy.edit(&slower(&copy)).expect("edited");
        copy.flush();
        std::fs::remove_file(home.path().join(OPEN)).expect("out of the way");
        drop(copy);
        assert_eq!(WorkingCopy::open(home.path(), "Worship Guitar").now().tempo_bpm, 61.0);
    }

    /// A song saved on another machine: its captures are found here, and that
    /// is no change of the player's.
    #[test]
    fn a_songs_captures_are_looked_for_on_this_machine() {
        let home = home();
        let mut song = library(home.path());
        let mut cab = signal::Block::signal("cab", "cab");
        cab.asset = Some(signal::AssetRef::path("captures/ir.wav"));
        song.stacks[0].patches[0].chain.lanes[0].blocks.push(cab);
        let copy = WorkingCopy::of_song(home.path(), song.clone());
        assert!(!copy.has_changes());
        assert!(copy.opened_on(&song));
        let blocks = &copy.now().stacks[0].patches[0].chain.lanes[0].blocks;
        let here = home.path().join("captures/ir.wav");
        assert_eq!(blocks.last().unwrap().asset, Some(signal::AssetRef::path(here.to_str().unwrap())));
    }

    #[test]
    fn a_songs_rig_keeps_its_changes_and_leaves_the_librarys_alone() {
        let home = home();
        let mut song = library(home.path());
        song.tempo_bpm = 88.0;
        let copy = WorkingCopy::of_song(home.path(), song.clone());
        copy.edit(&slower(&copy)).expect("edited");
        drop(copy);
        let again = WorkingCopy::of_song(home.path(), song.clone());
        assert!(again.has_changes());
        assert_eq!(again.now().tempo_bpm, 61.0, "back with the song");
        let before = library(home.path());
        assert!(again.save().expect("saved"));
        assert_eq!(library(home.path()), before, "the player's own of that name");
        assert_eq!(again.name(), "Worship Guitar 2");
        assert!(again.opened_on(&song), "still what the song brought");
        assert!(again.take_joined() && !again.has_changes());
        assert_eq!(WorkingCopy::open(home.path(), "Worship Guitar 2").now().tempo_bpm, 61.0);
        assert!(
            !WorkingCopy::of_song(home.path(), song).has_changes(),
            "the song's is as the song has it"
        );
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
