//! What a session keeps beside the document: the history's steps and marks
//! (the `history` contract's [`HistoryStore`]) and the song's versions,
//! checkpoints, backups and pruning (`project-file`'s [`ProjectFiles`]).
//!
//! - **A step** is kept with the document's version after it, so going back
//!   to it is the document as it was then ([`LoroProject::state_at`]),
//!   brought back as **one new step**: the difference from now, worked out
//!   as importing that state's text would (`session-text`), undone by one
//!   undo. Nothing of the history is rewritten. What a window edits is in
//!   the document and no step: before a mark is set, or something gone back
//!   to, what was edited since the last step is kept as one, so a mark is
//!   the song as it was, and nothing edited is out of reach.
//! - **A named step** gathers the document's steps into one undo
//!   ([`LoroProject::begin_group`]) as well as one name in the history.
//! - **A checkpoint** is a version of the song: its text as it was. It
//!   outlives a prune, which lets go of every update before now (a shallow
//!   snapshot kept in their place) and leaves every step before now listed
//!   but no longer restorable.
//! - **A backup** is a session folder of plain files: the song's text, its
//!   media (media from outside the folder copied in and pointed at), no
//!   history; opening it builds one from the text.
//! - **Opening a checkpoint** brings the song back to it as one new step
//!   and calls it the version open (old Studio forked a branch of its
//!   database; here the history stays one line, the checkpoint's text kept).
//!   The song's own version is kept as text when it's left, and opening it
//!   brings that back. A checkpoint stays as it was made: what was changed
//!   with one open is kept, when it's left, as a version of its own beside
//!   it (`Mix A (changed)`). An undo, a redo or a restore that goes back
//!   over the opening of a version leaves the one open and opens the one it
//!   comes to, as opening it by name does.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use history::{
    By, History, HistoryAction, HistoryAnswer, HistoryError, HistoryQuery, HistoryStore, Mark, NewStep, RestoreTo, Revision, Step,
    unique_mark_name,
};
use project::{ProjectAction, ProjectError, ProjectState};
use project_file::{
    BackupReport, EXTENSION as FILE_EXTENSION, FileDone, IntegrityCheck, MAIN_VERSION, ProjectFile, ProjectFileAction, ProjectFileAnswer,
    ProjectFileError, ProjectFileQuery, ProjectFiles, SavedCheck, SongFile, Version, When, backup_path, prune_plan,
};

use crate::{EXTENSION, Folder, Inner, SessionHistory, StoreError, came_back::FileNow, fresh_peer, name_of, store::Checkpoint};

/// What's kept beside the document, in memory.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    pub history: History,
    /// The document's version after each step (0: as it was opened).
    pub versions: BTreeMap<u64, Vec<u8>>,
    pub files: ProjectFile,
    /// The version of the song open from each step on; before the first of
    /// them, the song's own.
    opened: BTreeMap<u64, String>,
    /// The openings of versions an undo or a redo can go back over.
    switches: Vec<Switch>,
}

/// One version opened in place of another, as a step of the document's.
#[derive(Debug)]
struct Switch {
    /// How many steps there were to undo once it was one of them.
    depth: usize,
    /// What was open before, by the version it was kept as.
    from: String,
    to: String,
    undone: bool,
}

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(i64::MAX))
}

fn disk(path: &Path) -> impl FnOnce(std::io::Error) -> ProjectFileError + '_ {
    move |why| ProjectFileError::Disk {
        path: path.display().to_string(),
        why: why.to_string(),
    }
}

fn kept_error(path: &Path) -> impl FnOnce(StoreError) -> ProjectFileError + '_ {
    move |why| ProjectFileError::Disk {
        path: path.display().to_string(),
        why: why.to_string(),
    }
}

impl Kept {
    /// A song never saved, as it opens.
    pub fn untitled(title: &str, version: Vec<u8>) -> Kept {
        Kept {
            versions: BTreeMap::from([(0, version)]),
            files: ProjectFile::default().opened(SongFile::untitled(title), When(now())),
            ..Kept::default()
        }
    }

    /// Opened again (a song made ready, swapped in): the songs opened
    /// lately as `before` has them, this one now the newest.
    pub fn reopened(&mut self, before: &ProjectFile) {
        if let Some(song) = self.files.song.clone() {
            self.files = before.opened(song, When(now()));
        }
    }

    /// What `folder`'s history file keeps, with the document as it opened.
    pub fn load(folder: &Folder, version: Vec<u8>, before: &ProjectFile) -> Result<Kept, StoreError> {
        let mut versions = BTreeMap::from([(0, version)]);
        let store = folder.store.store();
        let steps: Vec<Step> = store
            .steps()?
            .into_iter()
            .filter_map(|(revision, version, step)| {
                let step: Step = serde_json::from_str(&step).ok()?;
                versions.insert(u64::try_from(revision).ok()?, version);
                Some(step)
            })
            .collect();
        let marks = store.marks()?.into_iter().map(|(name, at, when)| Mark {
            name,
            at: Revision(u64::try_from(at).unwrap_or(0)),
            when: history::When(when),
        });
        let text = folder.text_file().display().to_string();
        let mut song = SongFile::at(folder.name.clone(), text.clone(), When(now()));
        song.versions.extend(store.checkpoints()?.into_iter().map(|checkpoint| Version {
            path: format!("{text}/{}", checkpoint.name),
            name: checkpoint.name,
            when: When(checkpoint.when),
            parent: checkpoint.parent,
        }));
        let opened: BTreeMap<u64, String> = store
            .open_versions()?
            .and_then(|opened| serde_json::from_str(&opened).ok())
            .unwrap_or_default();
        if let Some(open) = opened.values().next_back().filter(|open| song.version(open).is_some()) {
            song.open.clone_from(open);
        }
        Ok(Kept {
            history: History::from_parts(steps, marks, None, Revision(0)),
            versions,
            files: before.opened(song, When(now())),
            opened,
            switches: Vec::new(),
        })
    }
}

impl Inner {
    /// Write step `revision` to the history file, when there is one.
    fn keep_step(&self, revision: Revision) {
        let (Some(folder), Some(step), Some(version)) =
            (&self.folder, self.kept.history.step(revision), self.kept.versions.get(&revision.0))
        else {
            return;
        };
        let json = serde_json::to_string(step).expect("a step serializes");
        let version = version.clone();
        folder
            .store
            .write_until_done("a history step", move |store| store.put_step(revision.0 as i64, &version, &json));
    }

    /// Write `mark` to the history file, when there is one.
    fn keep_mark(&self, mark: &Mark) {
        let Some(folder) = &self.folder else { return };
        let (name, at, when) = (mark.name.clone(), mark.at.0 as i64, mark.when.0);
        folder
            .store
            .write_until_done("a mark", move |store| store.put_mark(&name, at, when));
    }

    /// Keep the history's last step as the document is now. Its revision.
    fn keep_last_step(&mut self) -> Revision {
        let revision = self.kept.history.revision();
        self.kept.versions.insert(revision.0, self.doc.version());
        self.keep_step(revision);
        revision
    }

    /// Whether the document was edited since the last step kept: a window's
    /// edits go into it and record none.
    fn edited_since_last_step(&self) -> bool {
        self.kept
            .versions
            .get(&self.kept.history.revision().0)
            .is_none_or(|version| !self.doc.is_at(version))
    }

    pub(crate) fn at(&self) -> crate::SongAt {
        crate::SongAt {
            revision: self.kept.history.revision().0,
            edited_since: self.edited_since_last_step(),
        }
    }

    /// Keep the song as it is now as a step, for what was edited since the
    /// last to have one to go back to.
    fn keep_as_a_step(&mut self, when: history::When) {
        self.kept.history = self.kept.history.record(NewStep {
            label: "Edits since the last step".into(),
            when,
            ..NewStep::default()
        });
        self.keep_last_step();
    }

    /// Keep the song as it was at `before` as a step called `was`, and as it
    /// is now, with what came in, as the next. The first one's revision.
    pub(crate) fn keep_two_steps(&mut self, before: Vec<u8>, was: &str, came: &str) -> u64 {
        let when = history::When(now());
        let last = self.kept.history.revision();
        let at = if last.0 > 0 && self.kept.versions.get(&last.0) == Some(&before) {
            last
        } else {
            self.kept.history = self.kept.history.record(NewStep {
                label: was.into(),
                when,
                ..NewStep::default()
            });
            let at = self.kept.history.revision();
            self.kept.versions.insert(at.0, before);
            self.keep_step(at);
            at
        };
        self.kept.history = self.kept.history.record(NewStep {
            label: came.into(),
            when,
            ..NewStep::default()
        });
        self.keep_last_step();
        at.0
    }

    /// The song as `to` has it, and the version of it open then; its file
    /// too, when it's what `to` names.
    fn aim(&self, to: &RestoreTo) -> Result<(String, String, Option<FileNow>), HistoryError> {
        let no_file = |why| HistoryError::NoSavedFile { why };
        match to {
            RestoreTo::SavedFile => {
                let file = self.file_now().map_err(no_file)?;
                Ok((file.text.clone(), self.version_open(), Some(file)))
            }
            RestoreTo::Version { name } => {
                let folder = self.folder.as_ref().ok_or_else(|| no_file("it has never been saved".into()))?;
                let versions = folder.store.store().checkpoints().map_err(|why| no_file(why.to_string()))?;
                let version = versions.into_iter().find(|version| version.name == *name);
                let text = version.ok_or_else(|| HistoryError::NoSuchVersion { name: name.clone() })?.text;
                Ok((text, self.version_open(), None))
            }
            RestoreTo::Step { .. } | RestoreTo::Mark { .. } => {
                let at = self.step_of(to)?;
                Ok((session_text::to_text(&self.state_after(at)?), self.version_at(at), None))
            }
        }
    }

    /// The step `to` names.
    fn step_of(&self, to: &RestoreTo) -> Result<Revision, HistoryError> {
        match to {
            RestoreTo::Step { revision } => Ok(*revision),
            // A mark is always set on a step. One at none is from a build
            // that set it on a song only windows had edited: what the song
            // was then isn't known, and as it was opened is something else.
            RestoreTo::Mark { name } => self
                .kept
                .history
                .mark(name)
                .map(|mark| mark.at)
                .filter(|at| *at > Revision(0))
                .ok_or(HistoryError::NotRestorable { revision: Revision(0) }),
            RestoreTo::SavedFile | RestoreTo::Version { .. } => Err(HistoryError::NotRestorable { revision: Revision(0) }),
        }
    }

    /// The document as it was after `at`, or why it can't be gone back to.
    fn state_after(&self, at: Revision) -> Result<ProjectState, HistoryError> {
        self.kept
            .versions
            .get(&at.0)
            .and_then(|version| self.doc.state_at(version))
            .ok_or(HistoryError::NotRestorable { revision: at })
    }

    /// Bring the document to `target` as one step (nothing when it's
    /// there already). Whether it changed.
    fn bring_to(&mut self, target: &str) -> Result<bool, String> {
        let actions = {
            let now = self.doc.state();
            but_not_said(session_text::import(target, &now).map_err(|why| why.to_string())?, &now)
        };
        if actions.is_empty() {
            return Ok(false);
        }
        self.run(&actions).map_err(|why| why.to_string())?;
        Ok(true)
    }

    /// Run `actions` as one step, kept in the history as it happens. An undo
    /// or a redo over the opening of a version opens the one it comes to.
    pub(crate) fn run(&mut self, actions: &[ProjectAction]) -> Result<(), ProjectError> {
        use project::HistoryAction::{Redo, Undo};
        if self.doc.redo_count() == 0 {
            // Something else was done since they were undone.
            self.kept.switches.retain(|switch| !switch.undone);
        }
        let steps = self.doc.undo_count();
        let crossed = |switch: &Switch| match actions {
            [ProjectAction::History(Undo)] => !switch.undone && switch.depth == steps,
            [ProjectAction::History(Redo)] => switch.undone && switch.depth == steps + 1,
            _ => false,
        };
        if self.kept.switches.iter().any(crossed) {
            self.leave_or_say();
        }
        self.about_to_change();
        self.doc.execute_all(actions)?;

        // One step can be a group of several: undone, it comes to what was
        // open before the first, done again to the last opened.
        let mut open: Option<String> = None;
        for switch in &mut self.kept.switches {
            if crossed(switch) {
                open = if switch.undone {
                    Some(switch.to.clone())
                } else {
                    open.or_else(|| Some(switch.from.clone()))
                };
                switch.undone = !switch.undone;
            }
        }
        // In the order of `switch_to`.
        if let Some(open) = open.as_deref().filter(|open| *open != MAIN_VERSION) {
            self.set_open(open);
        }
        self.keep();
        if let Some(open) = &open {
            self.set_open(open);
        }
        Ok(())
    }

    /// The name of the version open.
    fn version_open(&self) -> String {
        let song = self.kept.files.song.as_ref();
        song.map_or_else(|| MAIN_VERSION.to_owned(), |song| song.open.clone())
    }

    /// The version that was open at the step `at`.
    fn version_at(&self, at: Revision) -> String {
        let opened = self.kept.opened.range(..=at.0).next_back();
        opened.map_or_else(|| MAIN_VERSION.to_owned(), |(_, name)| name.clone())
    }

    /// Call the version open `name`, from the next step on.
    fn set_open(&mut self, name: &str) {
        let Some(song) = self.kept.files.song.as_mut().filter(|song| song.open != name) else {
            return;
        };
        name.clone_into(&mut song.open);
        self.kept.opened.insert(self.kept.history.revision().0 + 1, name.to_owned());
        if let Some(folder) = &self.folder {
            let opened = serde_json::to_string(&self.kept.opened).expect("names serialize");
            folder
                .store
                .write_until_done("the version open", move |store| store.set_open_versions(&opened));
        }
    }

    /// Open the version `name` in place of the one open, which is kept.
    /// Whether the document changed.
    fn open_version(&mut self, name: &str, now: When) -> Result<bool, ProjectFileError> {
        let open = self.version_open();
        if name == MAIN_VERSION && open == MAIN_VERSION {
            return Ok(false);
        }
        let folder = self.folder.as_ref().ok_or(ProjectFileError::Untitled)?;
        let history = folder.path.join(crate::HISTORY);
        let store = folder.store.store();
        let text = if name == MAIN_VERSION {
            store.main_text().map_err(kept_error(&history))?
        } else {
            let versions = store.checkpoints().map_err(kept_error(&history))?;
            versions
                .into_iter()
                .find(|version| version.name == name)
                .map(|version| version.text)
        };
        let text = text.ok_or_else(|| ProjectFileError::NoSuchVersion { name: name.to_owned() })?;
        let not_read = |why: String| ProjectFileError::Disk {
            path: name.to_owned(),
            why,
        };
        let target = rebuilt(&text).map_err(not_read)?;

        // The mix being auditioned isn't the version's.
        let ended = self.end_compare().map_err(|why| not_read(why.to_string()))?;
        let from = self.leave_version(now)?;
        if self.edited_since_last_step() {
            self.keep_as_a_step(history::When(now.0));
        }
        let changed = self.switch_to(name, from, &session_text::to_text(&target)).map_err(not_read)?;
        if changed || name != open {
            self.kept.history = self.kept.history.record(NewStep {
                action: Some("project_file.open_session".into()),
                label: format!("Open {name}"),
                when: history::When(now.0),
                ..NewStep::default()
            });
            self.keep_last_step();
        }
        Ok(changed || ended)
    }

    /// End a compare of mix snapshots in progress: the mix is as it was
    /// before it. Whether there was one.
    fn end_compare(&mut self) -> Result<bool, ProjectError> {
        let Some(end) = self.doc.ending_compare() else {
            return Ok(false);
        };
        self.run(&[end])?;
        Ok(true)
    }

    /// Bring the document to `target`, the version `name`'s, as one step,
    /// with what was open kept as `from`. Whether it changed.
    ///
    /// A version is named before the document is brought to it, and the
    /// song's own after: stopped between the two, what's there is never
    /// taken for the song's own version, and kept in its place.
    fn switch_to(&mut self, name: &str, from: String, target: &str) -> Result<bool, String> {
        let open = self.version_open();
        if name != MAIN_VERSION {
            self.set_open(name);
        }
        let brought = self.bring_to(target);
        match &brought {
            Ok(changed) => {
                self.set_open(name);
                if *changed && from != name {
                    self.kept.switches.push(Switch {
                        depth: self.doc.undo_count(),
                        from,
                        to: name.to_owned(),
                        undone: false,
                    });
                }
            }
            Err(_) => self.set_open(&open),
        }
        brought
    }

    /// Keep the version open as it is, before another takes its place: the
    /// song's own as text, another changed since it was opened as a version
    /// beside it. The version it's kept as.
    fn leave_version(&mut self, now: When) -> Result<String, ProjectFileError> {
        let open = self.version_open();
        let folder = self.folder.as_ref().ok_or(ProjectFileError::Untitled)?;
        let history = folder.path.join(crate::HISTORY);
        let store = folder.store.store();
        let state = self.doc.state();
        let text = session_text::to_text(&state);
        if open == MAIN_VERSION {
            store.set_main_text(&text).map_err(kept_error(&history))?;
            return Ok(open);
        }
        let versions = store.checkpoints().map_err(kept_error(&history))?;
        // An older build may have written the same song another way.
        let as_opened = versions.iter().find(|version| version.name == open).is_some_and(|version| {
            session_text::import(&version.text, &state).is_ok_and(|actions| but_not_said(actions, &state).is_empty())
        });
        if as_opened {
            return Ok(open);
        }
        if let Some(same) = versions.into_iter().find(|version| version.text == text) {
            return Ok(same.name);
        }
        if store.main_text().map_err(kept_error(&history))?.as_ref() == Some(&text) {
            return Ok(MAIN_VERSION.to_owned());
        }
        self.keep_changed_version(&open, text, now)
    }

    /// [`leave_version`](Self::leave_version), where there's nobody to
    /// refuse: what's left is in the document's history all the same.
    fn leave_or_say(&mut self) -> String {
        self.leave_version(When(now())).unwrap_or_else(|why| {
            tracing::warn!(%why, "the version of the song that was open couldn't be kept as it was left");
            self.version_open()
        })
    }

    /// Keep `text`, what the version `open` was changed to, as a version
    /// beside it. Its name.
    fn keep_changed_version(&mut self, open: &str, text: String, now: When) -> Result<String, ProjectFileError> {
        const CHANGED: &str = " (changed)";
        let folder = self.folder.as_ref().ok_or(ProjectFileError::Untitled)?;
        let song = self.kept.files.song.as_mut().ok_or(ProjectFileError::NoSong)?;
        let taken: Vec<&str> = song.versions.iter().map(|version| version.name.as_str()).collect();
        let name = unique_mark_name(&format!("{}{CHANGED}", open.strip_suffix(CHANGED).unwrap_or(open)), &taken);
        folder
            .store
            .store()
            .put_checkpoint(&Checkpoint {
                name: name.clone(),
                at: self.kept.history.revision().0 as i64,
                parent: Some(open.to_owned()),
                text,
                when: now.0,
            })
            .map_err(kept_error(&folder.path.join(crate::HISTORY)))?;
        song.versions.push(Version {
            path: format!("{}/{name}", folder.text_file().display()),
            name: name.clone(),
            when: now,
            parent: Some(open.to_owned()),
        });
        Ok(name)
    }
}

/// What brings the song back to how it was, without what was said about it:
/// comments are on the song, whichever version is open, and going back to an
/// older mix is often the answer to one. In a song that's kept on its beats
/// they stay on theirs when it goes back to another tempo, as its items do.
fn but_not_said(mut actions: Vec<ProjectAction>, now: &ProjectState) -> Vec<ProjectAction> {
    actions.retain(|action| !matches!(action, ProjectAction::Comments(_)));
    if !now.comments.is_empty()
        && actions.iter().any(|action| matches!(action, ProjectAction::Tempo(_)))
        && let Ok(then) = now.apply_all(&actions)
        && then.timebases.project.follows_beats()
    {
        let pinned = now.comments.clone().pinned(&then.tempo, true);
        actions.extend(then.comments.actions_to(&pinned).into_iter().map(ProjectAction::Comments));
    }
    actions
}

impl SessionHistory {
    /// Apply a restore on the copy that requested it. Keep the revision
    /// against that copy's update so history, peers and the next undo all
    /// refer to the same step.
    ///
    /// # Errors
    /// Unknown or unavailable revisions, or a copy not caught up with
    /// the song. A stale copy must never replace newer edits.
    pub fn restore_window(
        &self,
        to: RestoreTo,
        by: By,
        when: history::When,
        copy: &dyn project::Project,
        shared: &dyn sync::SharedDocument,
    ) -> Result<Revision, HistoryError> {
        self.close_abandoned(when);
        let action = HistoryAction::RestoreHistory { to: to.clone() };
        let revision = {
            let mut inner = self.inner();
            let now = inner.kept.history.revision();
            let refused = || HistoryError::NotRestorable {
                revision: if let RestoreTo::Step { revision } = &to { *revision } else { now },
            };
            let before = shared.version();
            if !inner.doc.is_at(&before.0) {
                return Err(refused());
            }
            let changes_to = |text: &str, current: &ProjectState| {
                session_text::import(text, current)
                    .map(|actions| but_not_said(actions, current))
                    .map_err(|_| refused())
            };
            let (actions, version, file) = if matches!(to, RestoreTo::SavedFile) {
                // Leave the live song available to frames and peers while the
                // worker reads, compares and validates the replacement.
                let folder = inner.folder.as_ref().ok_or_else(|| HistoryError::NoSavedFile {
                    why: "the song has never been saved".into(),
                })?;
                let (id, path, text, seen) = (inner.id, folder.path.clone(), folder.text_file(), folder.seen);
                let version = inner.version_open();
                drop(inner);
                let current = copy.state();
                let file = FileNow::read(&path, &text, &current).map_err(|why| HistoryError::NoSavedFile { why })?;
                let actions = changes_to(&file.text, &current)?;
                if !actions.is_empty() {
                    let _ = copy.prepare_batch(actions.clone());
                }
                if !file.unchanged(&path, &text) {
                    return Err(refused());
                }
                inner = self.inner();
                if inner.id != id
                    || inner.folder.as_ref().is_none_or(|f| f.text_file() != text || f.seen != seen)
                    || inner.version_open() != version
                    || !inner.doc.is_at(&before.0)
                    || !inner.doc.is_at(&shared.version().0)
                {
                    return Err(refused());
                }
                (actions, version, Some(file))
            } else {
                let (target, version, file) = inner.aim(&to)?;
                let actions = changes_to(&target, &copy.state())?;
                (actions, version, file)
            };
            let mut next = inner.kept.history.apply(&action, by, when)?;
            let open = inner.version_open();
            if version != open {
                // Stash the old version before the switch. Never overwrite
                // a version while a temporary comparison is on the bus.
                if inner.doc.ending_compare().is_some() {
                    return Err(refused());
                }
                inner.leave_or_say();
            }
            if inner.edited_since_last_step() {
                inner.keep_as_a_step(when);
                next = inner.kept.history.apply(&action, by, when)?;
            }
            if !actions.is_empty() {
                if !inner.doc.is_at(&shared.version().0) {
                    return Err(refused());
                }
                copy.execute_all(actions).map_err(|_| refused())?;
                // The background reader can briefly hold the copy. A
                // blocking state read waits for it without spinning.
                let changes = || shared.updates_since(before.clone()).map_err(|_| refused());
                let update = match changes()? {
                    Some(delta) => delta,
                    None => {
                        let _ = copy.state();
                        changes()?.ok_or_else(refused)?
                    }
                };
                // Keep the same crash ordering as switch_to.
                if version != MAIN_VERSION {
                    inner.set_open(&version);
                }
                if inner.take_in(vec![update]).is_err() {
                    inner.set_open(&open);
                    return Err(refused());
                }
            }
            inner.set_open(&version);
            inner.kept.history = next;
            let revision = inner.keep_last_step();
            inner.went_back(&to, file.as_ref());
            revision
        };
        self.changed();
        Ok(revision)
    }
}

impl HistoryStore for SessionHistory {
    fn record(&self, step: NewStep) -> Revision {
        self.close_abandoned(step.when);
        let mut inner = self.inner();
        inner.kept.history = inner.kept.history.record(step);
        inner.keep_last_step()
    }

    fn close_abandoned(&self, now: history::When) -> bool {
        {
            let mut inner = self.inner();
            if !inner.kept.history.is_abandoned(now) {
                return false;
            }
            inner.kept.history = inner.kept.history.expire(now);
            // Its undo ends where it does: what comes next isn't taken back with it.
            inner.doc.end_group();
        }
        self.release();
        true
    }

    fn apply(&self, action: HistoryAction, by: By, when: history::When) -> Result<Revision, HistoryError> {
        self.close_abandoned(when);
        let restored = {
            let mut inner = self.inner();
            let mut next = inner.kept.history.apply(&action, by, when)?;
            let mut restored = false;
            match &action {
                HistoryAction::BeginHistoryStep { name, .. } => {
                    inner.doc.begin_named_group(name);
                    self.hold();
                }
                HistoryAction::EndHistoryStep { .. } => inner.doc.end_group(),
                HistoryAction::MarkHistory { name } => {
                    // A mark names a step: one of the song as it is, that
                    // can be gone back to.
                    let last = inner.kept.history.revision();
                    let restorable = inner.kept.history.step(last).is_some_and(|step| step.restorable);
                    if !restorable || inner.edited_since_last_step() {
                        inner.keep_as_a_step(when);
                        next = inner.kept.history.apply(&action, by, when)?;
                    }
                    if let Some(mark) = next.mark(name) {
                        inner.keep_mark(mark);
                    }
                }
                HistoryAction::RemoveHistoryMark { name } => {
                    if let Some(folder) = &inner.folder {
                        let name = name.clone();
                        folder
                            .store
                            .write_until_done("a mark taken out", move |store| store.delete_mark(&name));
                    }
                }
                HistoryAction::RestoreHistory { to } => {
                    let at = inner.kept.history.revision();
                    let (target, version, file) = inner.aim(to)?;
                    let mut from = inner.version_open();
                    if version != from {
                        inner.end_compare().map_err(|_| HistoryError::NotRestorable { revision: at })?;
                        from = inner.leave_or_say();
                    }
                    if inner.edited_since_last_step() {
                        inner.keep_as_a_step(when);
                        next = inner.kept.history.apply(&action, by, when)?;
                    }
                    inner
                        .switch_to(&version, from, &target)
                        .map_err(|_| HistoryError::NotRestorable { revision: at })?;
                    inner.went_back(to, file.as_ref());
                    restored = true;
                }
            }
            inner.kept.history = next;
            if restored {
                inner.keep_last_step();
            }
            restored
        };
        if restored {
            self.changed();
        }
        if matches!(action, HistoryAction::EndHistoryStep { .. }) {
            self.release();
        }
        Ok(self.inner().kept.history.revision())
    }

    fn answer(&self, query: HistoryQuery) -> HistoryAnswer {
        self.inner().kept.history.answer(&query)
    }
}

/// A date and time from seconds since 1970: `2026-12-01 140507` (UTC).
pub(crate) fn stamp(seconds: i64) -> String {
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}{:02}{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Every file under `from` copied to `to`, but what `skip` says.
fn copy_tree(from: &Path, to: &Path, skip: &dyn Fn(&Path) -> bool) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let path = entry?.path();
        if skip(&path) {
            continue;
        }
        let into = to.join(path.file_name().unwrap_or_default());
        if path.is_dir() {
            copy_tree(&path, &into, skip)?;
        } else {
            fs::copy(&path, &into)?;
        }
    }
    Ok(())
}

/// Whether `path` is a sound, a video or MIDI by its name. A song from
/// someone else may name any file of this computer: only these are taken
/// into a folder that may be shared.
fn is_media(path: &Path) -> bool {
    const MEDIA: &[&str] = &[
        "wav", "wave", "wma", "mxf", "w64", "rf64", "bwf", "flac", "ogg", "oga", "opus", "mp3", "mp2", "m4a", "aac", "aif", "aiff", "aifc",
        "caf", "wv", "ape", "mid", "midi", "mp4", "m4v", "mov", "mkv", "webm", "avi",
    ];
    let extension = path.extension().map(|extension| extension.to_string_lossy().to_lowercase());
    extension.is_some_and(|extension| MEDIA.contains(&extension.as_str()))
}

fn size_of(path: &Path) -> u64 {
    match fs::metadata(path) {
        Ok(meta) if meta.is_dir() => fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| size_of(&entry.path()))
            .sum(),
        Ok(meta) => meta.len(),
        Err(_) => 0,
    }
}

/// A song's text read whole into an empty project, as opening it would.
pub(crate) fn rebuilt(text: &str) -> Result<ProjectState, String> {
    let empty = ProjectState::default();
    let actions = session_text::import(text, &empty).map_err(|why| why.to_string())?;
    empty.apply_all(&actions).map_err(|why| why.to_string())
}

/// What a backup is missing, said: the song's sound files that weren't
/// there to be copied, the first few by name. None with all of them.
fn left_out(missing: &BTreeSet<&str>) -> Option<String> {
    const NAMED: usize = 3;
    let count = missing.len();
    let named: Vec<&str> = missing.iter().take(NAMED).copied().collect();
    let more = if count > NAMED { ", …" } else { "" };
    (count > 0).then(|| {
        format!(
            "{count} of the song's sound files weren't copied (not there, or not sound by their name): {}{more}",
            named.join(", ")
        )
    })
}

/// `path` without `.session` on it.
fn without_extension(path: &str) -> &str {
    path.strip_suffix(FILE_EXTENSION).unwrap_or(path)
}

/// `state`, a song's in the folder `own`, its media beside it named by its
/// whole path.
pub(crate) fn named_whole(state: ProjectState, own: &Path) -> ProjectState {
    let Ok(own) = std::path::absolute(own) else { return state };
    let whole =
        |source: &str| (!source.is_empty() && Path::new(source).is_relative()).then(|| own.join(source).to_string_lossy().into_owned());
    let named: Vec<ProjectAction> = audio_item::sources_changed(state.items.all(), whole)
        .into_iter()
        .map(ProjectAction::Item)
        .collect();
    state.apply_all(&named).unwrap_or(state)
}

/// A song copied into a folder of its own.
pub struct SongCopied {
    /// As it's written there: its media named from there.
    pub state: ProjectState,
    /// The sound files it plays that weren't there to be copied, as it had
    /// them.
    pub missing: Vec<String>,
    /// How the copy reads back.
    pub check: IntegrityCheck,
}

/// The song `state`, kept in `folder` as `text_file`, copied into the new
/// folder `target` with every sound it plays, and read back.
fn copied_whole(folder: &Path, text_file: &Path, state: ProjectState, target: &Path) -> Result<SongCopied, ProjectFileError> {
    if target.exists() {
        return Err(ProjectFileError::AlreadyThere {
            path: target.display().to_string(),
        });
    }
    let skip = |path: &Path| {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        name.starts_with(crate::HISTORY) || name.starts_with('.') || path == text_file || path.starts_with(target) || name == "Backups"
    };
    copy_tree(folder, target, &skip).map_err(disk(target))?;
    // Media from outside the folder, copied in and pointed at.
    // Each file once, however many items, takes and guides name it.
    let mut copied: BTreeMap<&str, String> = BTreeMap::new();
    let mut missing: BTreeSet<&str> = BTreeSet::new();
    for source in audio_item::sources(state.items.all()).filter(|source| !source.is_empty()) {
        if copied.contains_key(source) {
            continue;
        }
        // Copied with the song's own folder: played there, by the name
        // it has from the backup's.
        let source_path = Path::new(source);
        let inside = source_path.strip_prefix(folder).unwrap_or(source_path);
        let is_inside = inside.components().all(|part| matches!(part, std::path::Component::Normal(_)));
        if is_inside && target.join(inside).is_file() {
            if source_path.is_absolute() {
                copied.insert(source, inside.to_string_lossy().into_owned());
            }
            continue;
        }
        let source_path = folder.join(source_path);
        if !source_path.is_file() || !is_media(&source_path) {
            missing.insert(source);
            continue;
        }
        let media = target.join("media");
        fs::create_dir_all(&media).map_err(disk(&media))?;
        // Never the name of one copied with the song's own folder.
        let name = source_path.file_name().unwrap_or_default().to_string_lossy();
        let file = (copied.len() + 1..)
            .map(|n| format!("{n}-{name}"))
            .find(|file| !media.join(file).exists())
            .expect("a name is free among this many");
        fs::copy(&source_path, media.join(&file)).map_err(disk(&source_path))?;
        copied.insert(source, format!("media/{file}"));
    }
    let repoint: Vec<ProjectAction> = audio_item::sources_changed(state.items.all(), |source| copied.get(source).cloned())
        .into_iter()
        .map(ProjectAction::Item)
        .collect();
    let mut state = state.apply_all(&repoint).map_err(|why| ProjectFileError::Disk {
        path: target.display().to_string(),
        why: why.to_string(),
    })?;
    // A compare in progress isn't the song's text's.
    state.snapshots.comparing = None;
    let text = session_text::to_text(&state);
    let file = target.join(format!("{}.{EXTENSION}", name_of(target)));
    fs::write(&file, &text).map_err(disk(&file))?;
    // Read back whole, as opening it would.
    let read = fs::read_to_string(&file).map_err(disk(&file))?;
    let check = match rebuilt(&read) {
        Ok(opened) => IntegrityCheck {
            ok: opened == state && missing.is_empty(),
            opened: true,
            versions: 1,
            steps: 1,
            song_loaded: opened == state,
            why: if opened == state {
                left_out(&missing)
            } else {
                Some("the copy reads back as a different song".into())
            },
        },
        Err(why) => IntegrityCheck {
            ok: false,
            why: Some(why),
            ..IntegrityCheck::default()
        },
    };
    let missing = missing.into_iter().map(str::to_owned).collect();
    Ok(SongCopied { state, missing, check })
}

impl SessionHistory {
    /// The song as its text is written in another folder: media beside it is
    /// named by its whole path, or the copy would look for it there and play
    /// nothing.
    pub fn for_another_folder(&self) -> ProjectState {
        let state = self.state();
        match self.folder() {
            Some(own) => named_whole(state, &own),
            None => state,
        }
    }

    /// A backup of the song as it is: a session folder of plain files.
    fn backup(&self, to: Option<&str>, now: When) -> Result<BackupReport, ProjectFileError> {
        let (folder, text_file, state) = {
            let inner = self.inner();
            let folder = inner.folder.as_ref().ok_or(ProjectFileError::Untitled)?;
            (folder.path.clone(), folder.text_file(), inner.doc.state())
        };
        let target = PathBuf::from(without_extension(&backup_path(&text_file.display().to_string(), to, &stamp(now.0))));
        let copied = copied_whole(&folder, &text_file, state, &target)?;
        Ok(BackupReport {
            path: target.display().to_string(),
            bytes: size_of(&target),
            check: copied.check,
        })
    }

    /// The song in `folder`, open here or not, copied into the new folder
    /// `target` as a [backup](project_file::ProjectFileAction::BackupSession)
    /// is: its text, its media beside it and whatever it plays from
    /// elsewhere. The song itself is only read.
    ///
    /// # Errors
    /// It can't be read, or `target` is there or can't be written.
    pub fn copy_of_song(&self, folder: &Path, target: &Path) -> Result<SongCopied, ProjectFileError> {
        let read = self.song_state(folder).map_err(|why| ProjectFileError::Disk {
            path: folder.display().to_string(),
            why: why.to_string(),
        })?;
        let (text_file, state) = match read {
            Some((state, _)) => (crate::song_file(folder), state),
            None => {
                let inner = self.inner();
                let open = inner.folder.as_ref().ok_or(ProjectFileError::Untitled)?;
                (open.text_file(), inner.doc.state())
            }
        };
        copied_whole(folder, &text_file, state, target)
    }

    /// Lets go of every update before now (a shallow snapshot kept in their
    /// place): the bytes given back. Every step before now stays listed,
    /// no longer restorable.
    fn compact(&self) -> Result<u64, ProjectFileError> {
        let mut inner = self.inner();
        let reclaimed = match &inner.folder {
            Some(folder) => {
                let history = folder.path.join(crate::HISTORY);
                let upto = folder.store.store().last_update().map_err(kept_error(&history))?;
                folder
                    .store
                    .store()
                    .compact(upto, &inner.doc.shallow_snapshot())
                    .map_err(kept_error(&history))?
            }
            None => 0,
        };
        let now = inner.kept.history.revision();
        inner.kept.history = inner.kept.history.unrestorable_upto(now);
        for step in inner.kept.history.steps().iter().map(|step| step.revision).collect::<Vec<_>>() {
            inner.keep_step(step);
        }
        Ok(reclaimed)
    }

    /// Save as a session in `folder`, the song kept as it is: the folder's
    /// history begins with the whole document.
    fn save_as(&self, folder: &Path) -> Result<PathBuf, ProjectFileError> {
        if folder.join(crate::HISTORY).exists() || crate::song_file(folder).exists() || crate::old_studio(folder) {
            return Err(ProjectFileError::AlreadyThere {
                path: folder.display().to_string(),
            });
        }
        fs::create_dir_all(folder).map_err(disk(folder))?;
        {
            let mut inner = self.inner();
            let history = folder.join(crate::HISTORY);
            let store = crate::Store::open(&history).map_err(kept_error(&history))?;
            store.append(&inner.doc.snapshot()).map_err(kept_error(&history))?;
            let kept_version = inner.doc.version();
            inner.folder = Some(Folder::new(folder, store, kept_version, 1));
            for step in inner.kept.history.steps().iter().map(|step| step.revision).collect::<Vec<_>>() {
                inner.keep_step(step);
            }
            for mark in inner.kept.history.marks() {
                inner.keep_mark(mark);
            }
        }
        self.save().map_err(|why| ProjectFileError::Disk {
            path: folder.display().to_string(),
            why: why.to_string(),
        })
    }

    /// An empty song: in `to` (a new session folder) or untitled, its
    /// tempo and form set as one step.
    fn new_song(&self, new: &project_file::NewSong) -> Result<SongFile, ProjectFileError> {
        if new.from.is_some() {
            return Err(ProjectFileError::NotYet {
                why: "a song from a folder of stems or a REAPER project: open the project instead".into(),
            });
        }
        if new.key.is_some() {
            return Err(ProjectFileError::NotYet {
                why: "a new song's key isn't set yet: set it on the key track once it's made".into(),
            });
        }
        let title = new.title.clone();
        let song = match &new.to {
            Some(to) => {
                let folder = PathBuf::from(without_extension(to));
                self.create(&folder).map_err(|why| match why {
                    crate::SessionError::AlreadyASession { path } => ProjectFileError::AlreadyThere { path },
                    other => ProjectFileError::Disk {
                        path: folder.display().to_string(),
                        why: other.to_string(),
                    },
                })?;
                let text = self.text_file().map(|file| file.display().to_string()).unwrap_or_default();
                SongFile::at(title.unwrap_or_else(|| name_of(&folder)), text, When(now()))
            }
            None => {
                let title = title.unwrap_or_else(|| "Untitled".into());
                let doc = loro_project::LoroProject::new(fresh_peer());
                let version = doc.version();
                self.leave_for(Inner {
                    doc,
                    id: crate::fresh_document(),
                    folder: None,
                    fresh: true,
                    kept: Kept::untitled(&title, version),
                });
                SongFile::untitled(title)
            }
        };
        let tempo = new.tempo.unwrap_or(project_file::DEFAULT_TEMPO);
        let mut actions = vec![ProjectAction::Tempo(tempo_map::TempoAction::SetTempoAt { at: 0.0, bpm: tempo })];
        let bar = 240.0 / tempo;
        let mut at = 0.0;
        for (n, section) in new.sections()?.iter().enumerate() {
            let end = at + f64::from(section.bars) * bar;
            actions.push(ProjectAction::Marker(marker::MarkerAction::AddRegion {
                region: marker::Region::new(marker::MarkId(n as u64 + 1), at, end, section.kind.clone()),
            }));
            at = end;
        }
        self.execute_all(&actions).map_err(|why| ProjectFileError::Disk {
            path: song.path.clone().unwrap_or_default(),
            why: why.to_string(),
        })?;
        Ok(song)
    }

    /// The song's text and where it was, for a saved file given by its
    /// `.session` or its folder.
    fn saved_text(path: &str) -> Result<String, ProjectFileError> {
        let path = Path::new(path);
        let file = if path.is_dir() {
            crate::song_file(path)
        } else {
            path.to_path_buf()
        };
        fs::read_to_string(&file).map_err(disk(&file))
    }
}

impl ProjectFiles for SessionHistory {
    fn run(&self, action: ProjectFileAction, now: When) -> Result<FileDone, ProjectFileError> {
        let next = self.inner().kept.files.apply(&action, now)?;
        let disk_error = |why: crate::SessionError| ProjectFileError::Disk {
            path: self.folder().map(|f| f.display().to_string()).unwrap_or_default(),
            why: why.to_string(),
        };
        let done = match &action {
            ProjectFileAction::NewSession(new) => {
                let song = self.new_song(new)?;
                let mut inner = self.inner();
                inner.kept.files = inner.kept.files.opened(song, now);
                return Ok(FileDone::Done);
            }
            ProjectFileAction::OpenSession {
                name: None,
                path: Some(path),
            } => {
                self.open(Path::new(path)).map_err(|why| match why {
                    crate::SessionError::InAnotherSongsFolder { path, song } => ProjectFileError::InAnotherSongsFolder { path, song },
                    why => disk_error(why),
                })?;
                return Ok(FileDone::Done);
            }
            ProjectFileAction::OpenAsItsOwnSong { path } => {
                let text = Path::new(path);
                let file = crate::copy_into(text, &crate::folder_for(text)).map_err(|why| ProjectFileError::Disk {
                    path: path.clone(),
                    why: why.to_string(),
                })?;
                self.open(&file).map_err(disk_error)?;
                return Ok(FileDone::Saved {
                    path: file.display().to_string(),
                });
            }
            ProjectFileAction::OpenSession { name: Some(name), .. } => {
                let changed = self.inner().open_version(name, now)?;
                if changed {
                    self.changed();
                }
                return Ok(FileDone::Done);
            }
            ProjectFileAction::OpenSession { .. } => FileDone::Done,
            ProjectFileAction::SaveSession { to: None } => FileDone::Saved {
                path: self.save().map_err(disk_error)?.display().to_string(),
            },
            ProjectFileAction::SaveSession { to: Some(to) } => {
                if self.folder().is_none() {
                    let saved = self.save_as(Path::new(without_extension(to)))?;
                    let mut inner = self.inner();
                    let song = SongFile::at(
                        inner
                            .kept
                            .files
                            .song
                            .as_ref()
                            .map_or_else(|| "Untitled".into(), |s| s.title.clone()),
                        saved.display().to_string(),
                        now,
                    );
                    inner.kept.files = inner.kept.files.opened(song, now);
                    return Ok(FileDone::Saved {
                        path: saved.display().to_string(),
                    });
                }
                let file = if to.ends_with(FILE_EXTENSION) {
                    to.clone()
                } else {
                    format!("{to}{FILE_EXTENSION}")
                };
                // A copy is a new file: never over another song, nor the
                // place of one's text not saved yet, nor beside one, where
                // opening it would open that song.
                let path = std::path::absolute(&file).map_err(disk(Path::new(&file)))?;
                let path = path.as_path();
                let folder = path.parent().unwrap_or(Path::new(""));
                let own = crate::song_file(folder);
                let unsaved = folder.join(crate::HISTORY).exists();
                let there = || ProjectFileError::AlreadyThere { path: file.clone() };
                if path != own && crate::own_file::is_a_songs(folder) {
                    let song = project_file::title_of(&own.display().to_string());
                    return Err(ProjectFileError::InAnotherSongsFolder { path: file, song });
                }
                if path == own {
                    if unsaved {
                        return Err(there());
                    }
                    fs::create_dir_all(folder).map_err(disk(folder))?;
                }
                let text = session_text::to_text(&self.for_another_folder());
                crate::disk::write_over(path, &text, None).map_err(disk_error)?.ok_or_else(there)?;
                FileDone::Saved { path: file }
            }
            ProjectFileAction::CheckpointSession { name } => {
                self.save().map_err(disk_error)?;
                let inner = self.inner();
                let folder = inner.folder.as_ref().ok_or(ProjectFileError::Untitled)?;
                let history = folder.path.join(crate::HISTORY);
                folder
                    .store
                    .store()
                    .put_checkpoint(&Checkpoint {
                        name: name.clone(),
                        at: inner.kept.history.revision().0 as i64,
                        parent: inner.kept.files.song.as_ref().map(|song| song.open.clone()),
                        text: session_text::to_text(&inner.doc.state()),
                        when: now.0,
                    })
                    .map_err(kept_error(&history))?;
                FileDone::Done
            }
            ProjectFileAction::BackupSession { to } => FileDone::Backup(self.backup(to.as_deref(), now)?),
            ProjectFileAction::PruneCheckpoints {
                keep,
                older_than_days,
                dry_run,
            } => {
                let song = self.inner().kept.files.song.clone().ok_or(ProjectFileError::NoSong)?;
                let mut pruned = prune_plan(&song, *keep, *older_than_days, now);
                if !dry_run {
                    {
                        let inner = self.inner();
                        if let Some(folder) = &inner.folder {
                            let history = folder.path.join(crate::HISTORY);
                            for name in &pruned.removed {
                                folder.store.store().delete_checkpoint(name).map_err(kept_error(&history))?;
                            }
                        }
                    }
                    pruned.reclaimed_bytes = self.compact()?;
                }
                FileDone::Pruned(pruned)
            }
            ProjectFileAction::CheckSavedSession { path } => {
                let text = Self::saved_text(path)?;
                let actions = session_text::import(&text, &self.state()).map_err(|why| ProjectFileError::Disk {
                    path: path.clone(),
                    why: why.to_string(),
                })?;
                FileDone::Checked(SavedCheck {
                    differences: actions
                        .iter()
                        .map(|action| {
                            serde_json::to_value(action)
                                .ok()
                                .and_then(|v| v.get("action")?.as_str().map(String::from))
                                .unwrap_or_else(|| "a change".into())
                        })
                        .collect(),
                })
            }
            // Reading old Studio's song is an importer's (`old-session`),
            // which the assembly holds and runs in this action's place.
            ProjectFileAction::ImportOldSession { .. } | ProjectFileAction::ImportShow { .. } => {
                return Err(ProjectFileError::NotYet {
                    why: "importing a song is the engine's: run it there".into(),
                });
            }
            // In words, which are the engine's too.
            ProjectFileAction::CompareCopy { .. } | ProjectFileAction::MergeCopy { .. } => {
                return Err(ProjectFileError::NotYet {
                    why: "bringing in another copy is the engine's: run it there".into(),
                });
            }
            ProjectFileAction::ChooseLightShow { .. } => {
                return Err(ProjectFileError::NotYet {
                    why: "choosing a light show is the engine's: run it there".into(),
                });
            }
        };
        self.inner().kept.files = next;
        Ok(done)
    }

    fn read(&self, query: ProjectFileQuery) -> ProjectFileAnswer {
        let mut inner = self.inner();
        let mut answer = inner.kept.files.answer(&query);
        // What only the document and its files on disk know.
        match &mut answer {
            ProjectFileAnswer::Versions {
                unsaved: Some(unsaved), ..
            } => *unsaved = inner.is_saved() != Some(true),
            ProjectFileAnswer::SongFile(Some(song)) => song.came_back = inner.came_back().cloned(),
            _ => {}
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_stamp_is_the_utc_date_and_time() {
        assert_eq!(super::stamp(0), "1970-01-01 000000");
        assert_eq!(super::stamp(1_764_597_907), "2025-12-01 140507");
    }
}
