//! What a session keeps beside the document: the history's steps and marks
//! (the `history` contract's [`HistoryStore`]) and the song's versions,
//! checkpoints, backups and pruning (`project-file`'s [`ProjectFiles`]).
//!
//! - **A step** is kept with the document's version after it, so going back
//!   to it is the document as it was then ([`LoroProject::state_at`]),
//!   brought back as **one new step**: the difference from now, worked out
//!   as importing that state's text would (`session-text`), undone by one
//!   undo. Nothing of the history is rewritten.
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

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use history::{
    By, History, HistoryAction, HistoryAnswer, HistoryError, HistoryQuery, HistoryStore, Mark, NewStep, RestoreTo, Revision, Step,
};
use project::{ProjectAction, ProjectState};
use project_file::{
    BackupReport, EXTENSION as FILE_EXTENSION, FileDone, IntegrityCheck, MAIN_VERSION, ProjectFile, ProjectFileAction, ProjectFileAnswer,
    ProjectFileError, ProjectFileQuery, ProjectFiles, SavedCheck, SongFile, Version, When, backup_path, prune_plan,
};

use crate::{EXTENSION, Folder, Inner, SessionHistory, StoreError, fresh_peer, name_of, store::Checkpoint};

/// What's kept beside the document, in memory.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    pub history: History,
    /// The document's version after each step (0: as it was opened).
    pub versions: BTreeMap<u64, Vec<u8>>,
    pub files: ProjectFile,
}

fn now() -> i64 {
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
        Ok(Kept {
            history: History::from_parts(steps, marks, None, Revision(0)),
            versions,
            files: before.opened(song, When(now())),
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
    fn bring_to(&mut self, target: &ProjectState) -> Result<bool, String> {
        let actions = session_text::import(&session_text::to_text(target), &self.doc.state()).map_err(|why| why.to_string())?;
        if actions.is_empty() {
            return Ok(false);
        }
        self.doc.execute_all(&actions).map_err(|why| why.to_string())?;
        self.keep();
        Ok(true)
    }
}

impl HistoryStore for SessionHistory {
    fn record(&self, step: NewStep) -> Revision {
        self.close_abandoned(step.when);
        let mut inner = self.inner();
        inner.kept.history = inner.kept.history.record(step);
        let revision = inner.kept.history.revision();
        let version = inner.doc.version();
        inner.kept.versions.insert(revision.0, version);
        inner.keep_step(revision);
        revision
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
            let next = inner.kept.history.apply(&action, by, when)?;
            let mut restored = false;
            match &action {
                HistoryAction::BeginHistoryStep { .. } => {
                    inner.doc.begin_group();
                    self.hold();
                }
                HistoryAction::EndHistoryStep { .. } => inner.doc.end_group(),
                HistoryAction::MarkHistory { name } => {
                    if let (Some(folder), Some(mark)) = (&inner.folder, next.mark(name)) {
                        let (name, at, when) = (name.clone(), mark.at.0 as i64, mark.when.0);
                        folder
                            .store
                            .write_until_done("a mark", move |store| store.put_mark(&name, at, when));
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
                    let at = match to {
                        RestoreTo::Step { revision } => *revision,
                        RestoreTo::Mark { name } => inner.kept.history.mark(name).map_or(Revision(0), |mark| mark.at),
                    };
                    let target = inner.state_after(at)?;
                    inner.bring_to(&target).map_err(|_| HistoryError::NotRestorable { revision: at })?;
                    restored = true;
                }
            }
            inner.kept.history = next;
            let revision = inner.kept.history.revision();
            if restored {
                let version = inner.doc.version();
                inner.kept.versions.insert(revision.0, version);
                inner.keep_step(revision);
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
fn stamp(seconds: i64) -> String {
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

impl SessionHistory {
    /// The song as its text is written in another folder: media beside it is
    /// named by its whole path, or the copy would look for it there and play
    /// nothing.
    fn for_another_folder(&self) -> ProjectState {
        let state = self.state();
        let Some(own) = self.folder().and_then(|own| std::path::absolute(own).ok()) else {
            return state;
        };
        let whole =
            |source: &str| (!source.is_empty() && Path::new(source).is_relative()).then(|| own.join(source).to_string_lossy().into_owned());
        let named: Vec<ProjectAction> = audio_item::sources_changed(state.items.all(), whole)
            .into_iter()
            .map(ProjectAction::Item)
            .collect();
        state.apply_all(&named).unwrap_or(state)
    }

    /// A backup of the song as it is: a session folder of plain files.
    fn backup(&self, to: Option<&str>, now: When) -> Result<BackupReport, ProjectFileError> {
        let (folder, text_file, state) = {
            let inner = self.inner();
            let folder = inner.folder.as_ref().ok_or(ProjectFileError::Untitled)?;
            (folder.path.clone(), folder.text_file(), inner.doc.state())
        };
        let target = PathBuf::from(without_extension(&backup_path(&text_file.display().to_string(), to, &stamp(now.0))));
        if target.exists() {
            return Err(ProjectFileError::AlreadyThere {
                path: target.display().to_string(),
            });
        }
        let skip = |path: &Path| {
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            name.starts_with(crate::HISTORY)
                || name.starts_with('.')
                || *path == text_file
                || path.starts_with(&target)
                || name == "Backups"
        };
        copy_tree(&folder, &target, &skip).map_err(disk(&target))?;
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
            let inside = source_path.strip_prefix(&folder).unwrap_or(source_path);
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
        let file = target.join(format!("{}.{EXTENSION}", name_of(&target)));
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
        Ok(BackupReport {
            path: target.display().to_string(),
            bytes: size_of(&target),
            check,
        })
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
        let text = folder.join(format!("{}.{EXTENSION}", name_of(folder)));
        if folder.join(crate::HISTORY).exists() || text.exists() || crate::old_studio(folder) {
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
                *self.inner() = Inner {
                    doc,
                    id: crate::fresh_document(),
                    folder: None,
                    kept: Kept::untitled(&title, version),
                };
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
            path.join(format!("{}.{EXTENSION}", name_of(path)))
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
                crate::refuse_in_another_songs_folder(Path::new(path))
                    .map_err(|_| ProjectFileError::InAnotherSongsFolder { path: path.clone() })?;
                let folder = PathBuf::from(path);
                let folder = if path.ends_with(FILE_EXTENSION) {
                    folder.parent().map(Path::to_path_buf).unwrap_or_default()
                } else {
                    folder
                };
                self.open(&folder).map_err(disk_error)?;
                return Ok(FileDone::Done);
            }
            ProjectFileAction::OpenSession { name: Some(name), .. } => {
                if name != MAIN_VERSION {
                    let text = {
                        let inner = self.inner();
                        let folder = inner.folder.as_ref().ok_or(ProjectFileError::Untitled)?;
                        let history = folder.path.join(crate::HISTORY);
                        let checkpoints = folder.store.store().checkpoints().map_err(kept_error(&history))?;
                        checkpoints
                            .into_iter()
                            .find(|checkpoint| checkpoint.name == *name)
                            .ok_or_else(|| ProjectFileError::NoSuchVersion { name: name.clone() })?
                            .text
                    };
                    let target = rebuilt(&text).map_err(|why| ProjectFileError::Disk { path: name.clone(), why })?;
                    let changed = self
                        .inner()
                        .bring_to(&target)
                        .map_err(|why| ProjectFileError::Disk { path: name.clone(), why })?;
                    if changed {
                        self.changed();
                    }
                }
                let mut inner = self.inner();
                if let Some(song) = inner.kept.files.song.as_mut() {
                    song.open.clone_from(name);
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
                let own = folder.join(format!("{}.{EXTENSION}", name_of(folder)));
                let unsaved = folder.join(crate::HISTORY).exists();
                let there = || ProjectFileError::AlreadyThere { path: file.clone() };
                if path != own && (unsaved || own.exists()) {
                    return Err(ProjectFileError::InAnotherSongsFolder { path: file });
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
            ProjectFileAction::ImportOldSession { .. } => {
                return Err(ProjectFileError::NotYet {
                    why: "importing an old song is the engine's: run it there".into(),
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
        self.inner().kept.files.answer(&query)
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
