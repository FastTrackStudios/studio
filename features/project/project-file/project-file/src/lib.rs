//! The song's file, as values: which song is open and where it is kept,
//! the versions its file holds (the song's own and its checkpoints, the
//! alternatives), whether it has changes not saved, backups, the songs
//! opened lately, and how an open is going.
//!
//! - [`ProjectFile`]: this device's view of the files: the song open (a
//!   [`SongFile`]), the [`Opening`] in progress, and [`ProjectFile::recent`].
//! - [`ProjectFileAction`] and [`ProjectFile::apply`]: what anyone can ask
//!   of the files, and when it's refused. The disk work (writing, copying,
//!   reading a file back) is the implementation's, after `apply` says yes;
//!   its answers are [`BackupReport`], [`SavedCheck`] and [`Pruned`].
//! - [`ProjectFileQuery`] and [`ProjectFile::answer`]: the reads.
//!
//! **Not document state.** None of this is in the project or synced as
//! the document: it is about the files on this device. An implementation
//! keeps it beside the session folder (versions: the file itself;
//! recent: the app's own settings). The steps of the song's history and
//! the marks on it are the `history` contract's.
//!
//! **Why its own folder.** `features/project/document/` holds the document
//! (`project`, `loro-project`, `session-text`, `session-history`): the
//! state and its store. This is about files and versions of them, and
//! another worker is editing that folder, so it is a feature of its own:
//! `features/project/project-file/`.
//!
//! From old Studio (`6985ad98f`): `SESSION_NEW`'s rules
//! (`engine-project/src/session_new.rs`: `section` at line 133, the
//! defaults and refusals in its description), the backup's target and
//! report (`engine-core/src/backup.rs`: `target` at line 58, `Check`), and
//! pruning (`engine-core/src/safety_net.rs`: `is_automatic` at 209,
//! `prune_plan` at 264). The `.session` there was one SQLite database
//! with branches; here a version is named by its path, whatever keeps it.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{format, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// When something happened: seconds since 1970 (UTC).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct When(pub i64);

/// The name of the song's own version, as the version list shows it.
pub const MAIN_VERSION: &str = "The song";
/// The extension of a song's file.
pub const EXTENSION: &str = ".session";
/// How many songs [`ProjectFile::recent`] keeps.
pub const MAX_RECENT: usize = 20;
/// The slowest and fastest tempo a new song may have (the transport's
/// `MIN_BPM` and `MAX_BPM`).
pub const TEMPO_RANGE: (f64, f64) = (20.0, 400.0);
/// The tempo a song made from a folder has, unless told.
pub const DEFAULT_TEMPO: f64 = 120.0;

/// One version a song's file keeps: the song's own, or a checkpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Version {
    /// [`MAIN_VERSION`], or the checkpoint's name.
    pub name: String,
    /// Where it is: `Song.session`, or `Song.session/Organized`.
    pub path: String,
    /// When it was last saved.
    pub when: When,
    /// The version it was forked from (it loads through it).
    #[serde(default)]
    pub parent: Option<String>,
}

impl Version {
    /// Whether it was forked before a rewrite (`Before <ACTION> <date
    /// time>`), not named by a person.
    pub fn is_automatic(&self) -> bool {
        is_automatic(&self.name)
    }
}

/// The song open, and its file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SongFile {
    pub title: String,
    /// Its own file; none until it is first saved.
    #[serde(default)]
    pub path: Option<String>,
    /// The versions its file keeps, the song's own first.
    #[serde(default)]
    pub versions: Vec<Version>,
    /// The version open now.
    pub open: String,
    /// Whether it has changes not saved.
    #[serde(default)]
    pub unsaved: bool,
}

impl SongFile {
    /// A song never saved.
    pub fn untitled(title: impl Into<String>) -> SongFile {
        SongFile {
            title: title.into(),
            path: None,
            versions: Vec::new(),
            open: String::from(MAIN_VERSION),
            unsaved: false,
        }
    }

    /// A song kept at `path`, its own version saved at `when`.
    pub fn at(title: impl Into<String>, path: impl Into<String>, when: When) -> SongFile {
        let path = path.into();
        SongFile {
            title: title.into(),
            versions: alloc::vec![Version {
                name: String::from(MAIN_VERSION),
                path: path.clone(),
                when,
                parent: None,
            }],
            path: Some(path),
            open: String::from(MAIN_VERSION),
            unsaved: false,
        }
    }

    pub fn version(&self, name: &str) -> Option<&Version> {
        self.versions.iter().find(|version| version.name == name)
    }
}

/// What an open is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OpenStep {
    /// Joining a live set.
    Joining,
    /// Fetching the song's files from another device.
    Fetching,
    /// Reading the song.
    Opening,
}

/// How an open is going (old `SESSION_OPENING`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Opening {
    #[default]
    Idle,
    Opening {
        step: OpenStep,
        title: String,
    },
    Failed {
        why: String,
    },
}

/// A song opened lately.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RecentSong {
    pub title: String,
    pub path: String,
    /// The version that was open.
    pub version: String,
    pub when: When,
    /// Its checkpoints, by name.
    #[serde(default)]
    pub alternatives: Vec<String>,
}

/// This device's files: the song open, an open in progress, and the songs
/// opened lately.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct ProjectFile {
    #[serde(default)]
    pub song: Option<SongFile>,
    #[serde(default)]
    pub opening: Opening,
    #[serde(default)]
    recent: Vec<RecentSong>,
}

impl ProjectFile {
    /// The songs opened lately, the newest first.
    pub fn recent(&self) -> &[RecentSong] {
        &self.recent
    }

    /// Once an open has finished: `song` is open, the open is idle, and the
    /// song is first of the recent ones (once, at most [`MAX_RECENT`]).
    pub fn opened(&self, song: SongFile, when: When) -> ProjectFile {
        let mut next = self.clone();
        if let Some(path) = &song.path {
            next.recent.retain(|recent| recent.path != *path);
            next.recent.insert(
                0,
                RecentSong {
                    title: song.title.clone(),
                    path: path.clone(),
                    version: song.open.clone(),
                    when,
                    alternatives: song
                        .versions
                        .iter()
                        .filter(|version| version.name != MAIN_VERSION)
                        .map(|version| version.name.clone())
                        .collect(),
                },
            );
            next.recent.truncate(MAX_RECENT);
        }
        next.song = Some(song);
        next.opening = Opening::Idle;
        next
    }

    /// Once an open has failed: the song open before stays.
    pub fn failed(&self, why: impl Into<String>) -> ProjectFile {
        ProjectFile {
            opening: Opening::Failed { why: why.into() },
            ..self.clone()
        }
    }

    /// The song now has changes not saved.
    pub fn edited(&self) -> ProjectFile {
        let mut next = self.clone();
        if let Some(song) = &mut next.song {
            song.unsaved = true;
        }
        next
    }

    fn song(&self) -> Result<&SongFile, ProjectFileError> {
        self.song.as_ref().ok_or(ProjectFileError::NoSong)
    }

    fn saved_song(&self) -> Result<(&SongFile, &str), ProjectFileError> {
        let song = self.song()?;
        let path = song.path.as_deref().ok_or(ProjectFileError::Untitled)?;
        Ok((song, path))
    }

    /// The files after `action` at `now`, or why it's refused. What the
    /// implementation then does on disk is in each action's description.
    pub fn apply(&self, action: &ProjectFileAction, now: When) -> Result<ProjectFile, ProjectFileError> {
        let mut next = self.clone();
        match action {
            ProjectFileAction::NewSession(new) => {
                let title = new.check()?;
                next.opening = Opening::Opening {
                    step: OpenStep::Opening,
                    title,
                };
            }
            ProjectFileAction::OpenSession { name, path } => {
                let title = match (name, path) {
                    (Some(name), None) => {
                        let song = self.song()?;
                        song.version(name)
                            .ok_or_else(|| ProjectFileError::NoSuchVersion { name: name.clone() })?;
                        song.title.clone()
                    }
                    (None, Some(path)) if !path.is_empty() => title_of(path),
                    _ => return Err(ProjectFileError::OpenWhat),
                };
                next.opening = Opening::Opening {
                    step: OpenStep::Opening,
                    title,
                };
            }
            ProjectFileAction::OpenAsItsOwnSong { path } => {
                if path.trim().is_empty() {
                    return Err(ProjectFileError::OpenWhat);
                }
                next.opening = Opening::Opening {
                    step: OpenStep::Opening,
                    title: title_of(path),
                };
            }
            ProjectFileAction::SaveSession { to } => {
                let song = next.song.as_mut().ok_or(ProjectFileError::NoSong)?;
                match (&song.path, to) {
                    (None, None) => return Err(ProjectFileError::Untitled),
                    (None, Some(to)) => {
                        let saved = SongFile::at(song.title.clone(), with_extension(to), now);
                        *song = saved;
                    }
                    (Some(_), Some(_)) => {}
                    (Some(_), None) => {
                        song.unsaved = false;
                        let open = song.open.clone();
                        if let Some(version) = song.versions.iter_mut().find(|version| version.name == open) {
                            version.when = now;
                        }
                    }
                }
            }
            ProjectFileAction::CheckpointSession { name } => {
                let (song, path) = self.saved_song()?;
                if name.trim().is_empty() {
                    return Err(ProjectFileError::NoName);
                }
                if song.version(name).is_some() {
                    return Err(ProjectFileError::VersionExists { name: name.clone() });
                }
                let version = Version {
                    name: name.clone(),
                    path: format!("{path}/{name}"),
                    when: now,
                    parent: Some(song.open.clone()),
                };
                let song = next.song.as_mut().ok_or(ProjectFileError::NoSong)?;
                song.unsaved = false;
                song.versions.push(version);
            }
            ProjectFileAction::BackupSession { .. }
            | ProjectFileAction::CheckSavedSession { .. }
            | ProjectFileAction::ChooseLightShow { .. } => {
                self.saved_song()?;
            }
            ProjectFileAction::CompareCopy { path } | ProjectFileAction::MergeCopy { path, .. } => {
                self.saved_song()?;
                if path.trim().is_empty() {
                    return Err(ProjectFileError::CopyRefused {
                        path: path.clone(),
                        why: "say which: its folder or its file".into(),
                    });
                }
            }
            ProjectFileAction::ImportOldSession { from, to, .. } | ProjectFileAction::ImportShow { from, to } => {
                if from.trim().is_empty() || to.trim().is_empty() {
                    return Err(ProjectFileError::ImportWhere);
                }
                next.opening = Opening::Opening {
                    step: OpenStep::Opening,
                    title: title_of(to),
                };
            }
            ProjectFileAction::PruneCheckpoints {
                keep,
                older_than_days,
                dry_run,
            } => {
                let song = self.song()?;
                if keep.is_none() && older_than_days.is_none() {
                    return Err(ProjectFileError::PruneByWhat);
                }
                if older_than_days.is_some_and(|days| !days.is_finite() || days < 0.0) {
                    return Err(ProjectFileError::PruneByWhat);
                }
                if !dry_run {
                    let pruned = prune_plan(song, *keep, *older_than_days, now);
                    if let Some(song) = &mut next.song {
                        song.versions.retain(|version| !pruned.removed.contains(&version.name));
                    }
                }
            }
        }
        Ok(next)
    }

    /// What a reader asked for.
    pub fn answer(&self, query: &ProjectFileQuery) -> ProjectFileAnswer {
        match query {
            ProjectFileQuery::ListVersions => {
                let mut versions: Vec<VersionRow> = self
                    .song
                    .iter()
                    .flat_map(|song| {
                        song.versions.iter().map(|version| VersionRow {
                            name: version.name.clone(),
                            path: version.path.clone(),
                            when: version.when,
                            open: version.name == song.open,
                        })
                    })
                    .collect();
                versions.sort_by(|a, b| b.when.cmp(&a.when).then(a.name.cmp(&b.name)));
                ProjectFileAnswer::Versions {
                    versions,
                    unsaved: self.song.as_ref().filter(|song| song.path.is_some()).map(|song| song.unsaved),
                }
            }
            ProjectFileQuery::ListRecent => ProjectFileAnswer::Recent(self.recent.clone()),
            ProjectFileQuery::GetOpening => ProjectFileAnswer::Opening(self.opening.clone()),
            ProjectFileQuery::GetSongFile => ProjectFileAnswer::SongFile(self.song.as_ref().map(|song| SongFileRow {
                title: song.title.clone(),
                file: song.path.clone(),
                version: song.open.clone(),
                came_back: None,
            })),
        }
    }
}

/// `path` with `.session` on it.
fn with_extension(path: &str) -> String {
    if path.ends_with(EXTENSION) {
        String::from(path)
    } else {
        format!("{path}{EXTENSION}")
    }
}

/// The name a path's file goes by: its last part, without its extension.
pub fn title_of(path: &str) -> String {
    let file = path.trim_end_matches('/').rsplit('/').next().unwrap_or(path);
    let stem = file
        .rsplit_once('.')
        .map_or(file, |(stem, _)| if stem.is_empty() { file } else { stem });
    String::from(stem)
}

/// Where a backup of the song at `song` goes: `to` as given (a folder, or
/// a path without an extension: the default name in it), else `Backups/`
/// beside the song; named `<stem> <stamp>.session` (old `backup::target`).
pub fn backup_path(song: &str, to: Option<&str>, stamp: &str) -> String {
    let name = format!("{} {stamp}{EXTENSION}", title_of(song));
    match to {
        Some(to) if title_of(to) == to.trim_end_matches('/').rsplit('/').next().unwrap_or(to) => {
            format!("{}/{name}", to.trim_end_matches('/'))
        }
        Some(to) => String::from(to),
        None => match song.trim_end_matches('/').rsplit_once('/') {
            Some((folder, _)) => format!("{folder}/Backups/{name}"),
            None => format!("Backups/{name}"),
        },
    }
}

/// One section of a new song's form: its kind and how many bars.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Section {
    pub kind: String,
    pub bars: u32,
}

/// A section as written: `Verse 8`, `Pre-Chorus 4`, `Chorus` (its kind's
/// bars: an intro or outro 4, the rest 8). Old `session_new::section`.
pub fn parse_section(text: &str) -> Result<Section, ProjectFileError> {
    let text = text.trim();
    let (kind, bars) = match text.rsplit_once(char::is_whitespace) {
        Some((kind, bars)) if !bars.is_empty() && bars.chars().all(|c| c.is_ascii_digit()) => {
            let bars = bars
                .parse()
                .map_err(|_| ProjectFileError::NotASection { text: String::from(text) })?;
            (kind.trim(), Some(bars))
        }
        _ => (text, None),
    };
    if kind.is_empty() || bars == Some(0) {
        return Err(ProjectFileError::NotASection { text: String::from(text) });
    }
    let squashed: String = kind
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let short = matches!(squashed.as_str(), "intro" | "in" | "outro");
    Ok(Section {
        kind: String::from(kind),
        bars: bars.unwrap_or(if short { 4 } else { 8 }),
    })
}

/// What a new song is made from.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct NewSong {
    /// A folder of multitracks or stems, or a REAPER project (`.RPP`); none
    /// for an empty song.
    #[serde(default)]
    pub from: Option<String>,
    /// Its name; the file's or the folder's when left out.
    #[serde(default)]
    pub title: Option<String>,
    /// `Eb`, `C#m`, `D minor`: the key track's to read.
    #[serde(default)]
    pub key: Option<String>,
    /// Beats a minute (120 from a folder when left out).
    #[serde(default)]
    pub tempo: Option<f64>,
    /// An empty song's sections from its start, in order (`Intro 4`).
    #[serde(default)]
    pub form: Vec<String>,
    /// Where to save it; untitled until its first save when left out.
    #[serde(default)]
    pub to: Option<String>,
    /// A template to start from. There are none yet.
    #[serde(default)]
    pub template: Option<String>,
}

impl NewSong {
    /// Its title, or why it can't be made.
    fn check(&self) -> Result<String, ProjectFileError> {
        if let Some(template) = &self.template {
            return Err(ProjectFileError::NoSuchTemplate { name: template.clone() });
        }
        if let Some(tempo) = self.tempo
            && !(TEMPO_RANGE.0..=TEMPO_RANGE.1).contains(&tempo)
        {
            return Err(ProjectFileError::TempoOutOfRange { tempo });
        }
        if self.from.is_some() && !self.form.is_empty() {
            return Err(ProjectFileError::FormFromFile);
        }
        self.sections()?;
        Ok(self.title.clone().unwrap_or_else(|| match &self.from {
            Some(from) => title_of(from),
            None => String::from("Untitled"),
        }))
    }

    /// Its form, read.
    pub fn sections(&self) -> Result<Vec<Section>, ProjectFileError> {
        self.form.iter().map(|text| parse_section(text)).collect()
    }

    /// Whether it is made from a REAPER project.
    pub fn is_from_project(&self) -> bool {
        self.from.as_deref().is_some_and(|from| from.to_ascii_lowercase().ends_with(".rpp"))
    }
}

/// Whether `name` is a checkpoint forked before a rewrite (`Before
/// <ACTION_ID> YYYY-MM-DD HH:MM`, maybe ` 2` after it): never one a person
/// named, nor a live set's `Before joining …` (old `safety_net::is_automatic`).
pub fn is_automatic(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("Before ") else {
        return false;
    };
    let Some((action, rest)) = rest.split_once(' ') else {
        return false;
    };
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let id = action.starts_with(|c: char| c.is_ascii_uppercase())
        && action.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    let mut words = rest.split(' ');
    let date = words.next().is_some_and(|d| {
        let mut parts = d.split('-');
        (0..3).all(|_| parts.next().is_some_and(digits)) && parts.next().is_none()
    });
    let time = words
        .next()
        .is_some_and(|t| t.split_once(':').is_some_and(|(h, m)| digits(h) && digits(m)));
    let tail = words.next().is_none_or(digits) && words.next().is_none();
    id && date && time && tail
}

/// What pruning lets go of, and what it leaves and why (old `Pruned`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Pruned {
    /// The checkpoints let go of (or that would be, for a dry run).
    pub removed: Vec<String>,
    /// Automatic checkpoints kept.
    pub kept: u32,
    /// Ones it would have let go of but did not: `name: why`.
    pub left: Vec<String>,
    /// Bytes the song's history gave back: the steps between checkpoints
    /// it let go of (none for a dry run).
    #[serde(default)]
    pub reclaimed_bytes: u64,
}

/// Which of `song`'s automatic checkpoints to let go of: those past the
/// newest `keep`, or made more than `older_than_days` before `now`; never
/// the one open nor one another was forked from (old `prune_plan`).
pub fn prune_plan(song: &SongFile, keep: Option<u32>, older_than_days: Option<f64>, now: When) -> Pruned {
    let mut automatic: Vec<&Version> = song.versions.iter().filter(|version| version.is_automatic()).collect();
    automatic.sort_by(|a, b| b.when.cmp(&a.when).then_with(|| b.name.cmp(&a.name)));
    let mut out = Pruned::default();
    for (n, version) in automatic.into_iter().enumerate() {
        let past_keep = keep.is_some_and(|keep| n >= keep as usize);
        let too_old = older_than_days.is_some_and(|days| (now.0 - version.when.0) as f64 > days * 86_400.0);
        let parent = song.versions.iter().any(|other| other.parent.as_deref() == Some(&version.name));
        if !(past_keep || too_old) {
            out.kept += 1;
        } else if version.name == song.open {
            out.left.push(format!("{}: it is the version open", version.name));
            out.kept += 1;
        } else if parent {
            out.left
                .push(format!("{}: another version was forked from it and opens through it", version.name));
            out.kept += 1;
        } else {
            out.removed.push(version.name.clone());
        }
    }
    out
}

/// A backup's integrity check: the copy opened and read whole.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct IntegrityCheck {
    pub ok: bool,
    /// It opened as a song file of this build's format.
    pub opened: bool,
    /// The versions it holds.
    pub versions: u32,
    /// The steps of the song's own version.
    pub steps: u32,
    /// The song loaded whole.
    pub song_loaded: bool,
    #[serde(default)]
    pub why: Option<String>,
}

/// What a backup came to (old `SESSION_BACKUP`'s answer).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BackupReport {
    pub path: String,
    pub bytes: u64,
    pub check: IntegrityCheck,
}

/// A saved file set beside the song open (old `SESSION_CHECK_SAVED`): the
/// same, or what differs, a line each.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct SavedCheck {
    pub differences: Vec<String>,
}

impl SavedCheck {
    pub fn is_same(&self) -> bool {
        self.differences.is_empty()
    }
}

/// Another copy of the song set beside the one open: what bringing it in
/// would do.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct CopyCompared {
    /// How many steps were made in it that aren't here, and the first and
    /// the last of them.
    pub steps: u32,
    pub since: Option<When>,
    pub until: Option<When>,
    /// What the song would have otherwise with it brought in, a line each;
    /// none when it has all of it already.
    pub changes: Vec<String>,
    /// What was changed in both since: the tracks and the song's own things.
    pub both_changed: Vec<String>,
    /// The copy as it was looked at, for [`ProjectFileAction::MergeCopy`].
    pub seen: String,
}

/// Another copy of the song brought in.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct CopyMerged {
    /// The step of the song's history from before: going back to it
    /// (`project_history.restore_history`) takes the copy out again.
    pub before: u64,
    /// How many sound files came along.
    pub media: u32,
}

/// Everything anyone can ask of the song's files. As JSON an action is
/// `{"action": "checkpoint_session", "name": "Mix A"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ProjectFileAction {
    /// Make a new song and open it in the background: empty with a form,
    /// from a folder (a track a file), or from a REAPER project (refused
    /// when its `.session` is there). The song open now is left, not saved.
    NewSession(NewSong),
    /// Leave the song open and open another: `name` a version of this song,
    /// or `path` any song. Not saved first.
    OpenSession {
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        path: Option<String>,
    },
    /// Leave the song open and open the `.session` at `path` as a song of its
    /// own, whichever folder it's in: a copy of it in a new folder beside
    /// that one, its media named where it is, never copied. The file itself
    /// stays as it is. For one that's refused as in another song's folder
    /// ([`ProjectFileError::InAnotherSongsFolder`]). Answers the new file.
    OpenAsItsOwnSong { path: String },
    /// Save the song to its own file, or to `to` and leave its own alone (an
    /// untitled song's first save with `to` names it). A copy goes in a folder
    /// of its own (`Mix two/Mix two.session`), never in another song's.
    SaveSession {
        #[serde(default)]
        to: Option<String>,
    },
    /// Save the song and fork a named version from it as it is now (old
    /// `SESSION_CHECKPOINT`). The song stays open under its own name.
    CheckpointSession { name: String },
    /// A consistent copy of the song's file, read back whole: to `to`, else
    /// `Backups/` beside it ([`backup_path`]). An existing file is never
    /// overwritten. Answers a [`BackupReport`]. Old `SESSION_BACKUP`.
    BackupSession {
        #[serde(default)]
        to: Option<String>,
    },
    /// Let go of older automatic checkpoints ([`prune_plan`]): keeping the
    /// newest `keep`, or none older than `older_than_days`; at least one of
    /// the two. Not undoable. Answers [`Pruned`]. Old
    /// `SESSION_CHECKPOINTS_PRUNE`.
    PruneCheckpoints {
        #[serde(default)]
        keep: Option<u32>,
        #[serde(default)]
        older_than_days: Option<f64>,
        #[serde(default)]
        dry_run: bool,
    },
    /// Reopen a saved file as a second song and set it beside the one open
    /// (old `SESSION_CHECK_SAVED`). Answers a [`SavedCheck`]; changes nothing.
    CheckSavedSession { path: String },
    /// What another copy of the song (its folder or its `.session` at
    /// `path`), worked on apart, would change here if it were brought in.
    /// Answers a [`CopyCompared`]; changes nothing, here or there.
    CompareCopy { path: String },
    /// Bring in what was done in another copy of the song (its folder or its
    /// `.session` at `path`) since the two were one, beside what was done
    /// here, as one step; the copy stays as it is. With `seen`
    /// ([`CopyCompared::seen`]) only as it was when it was compared. Answers
    /// a [`CopyMerged`].
    MergeCopy {
        path: String,
        #[serde(default)]
        seen: Option<String>,
    },
    /// Open a song old Studio saved (`from`: its song folder, a file in it,
    /// or its Styx folder) as a new session at `to`, built from it as one
    /// step and saved there. The old song is only read and stays as it
    /// was. Opening an old song any other way is refused with this offered
    /// ([`ProjectFileError::OldSession`]): importing is a choice. Answers an
    /// [`ImportReport`].
    ImportOldSession {
        from: String,
        to: String,
        /// Copy the media the song plays into the new session's folder, so
        /// it no longer needs the old song's. Off, it plays the old song's
        /// files where they are.
        #[serde(default)]
        copy_media: bool,
    },
    /// Make a new song at `to` of the show recorded in the folder `from`:
    /// each input a track, playing the show's own files, with the songs,
    /// the sections, the tempo and the markers where they were in the show.
    /// Answers an [`ImportReport`].
    ImportShow { from: String, to: String },
    /// Play the light show `name` (its file `Ignition/<name>.ignition` in
    /// the song's folder) in place of the one the song plays, as one undo
    /// step, and save the song naming it. A name with no file yet keeps the
    /// song's lighting and saves it as that show. With no name, changes
    /// nothing. Answers the show played and every show the song has.
    ChooseLightShow {
        #[serde(default)]
        name: Option<String>,
    },
}

/// What importing an old song came to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ImportReport {
    /// Which of old Studio's layouts it was in (`one_file`, `pair`,
    /// `pair_snapshot`, `styx`), or `show_recording`.
    pub format: String,
    pub title: String,
    /// The new session's folder and its text file.
    pub folder: String,
    pub file: String,
    /// How many of the project's actions built it.
    pub actions: u32,
    /// What it holds that the project can't yet.
    pub not_carried: Vec<NotCarriedNote>,
    /// The media copied into the new session, as it names them; none
    /// unless it was asked for.
    #[serde(default)]
    pub media_copied: Vec<String>,
    /// The media asked for that couldn't be copied: played from where it
    /// was, if it's there at all.
    #[serde(default)]
    pub media_not_copied: Vec<NotCopied>,
}

/// A file of the song's that wasn't copied, and why.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NotCopied {
    pub path: String,
    pub why: String,
}

/// One thing an imported song holds that the project doesn't: where, what
/// kind of thing, and what that means for the song, in words.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NotCarriedNote {
    pub place: String,
    pub what: String,
    pub said: String,
}

/// What a reader can ask of the song's files.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ProjectFileQuery {
    /// The song's versions, the newest first, and whether it has changes
    /// not saved (old `SESSION_VERSIONS`, `SESSION_ALTERNATIVES`).
    ListVersions,
    /// The songs opened lately (old `SESSION_RECENT`).
    ListRecent,
    /// How an open is going (old `SESSION_OPENING`).
    GetOpening,
    /// The song's title, file and the version open (old `SONG_INFO`'s
    /// part that isn't the project's).
    GetSongFile,
}

/// One version, as the version list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VersionRow {
    pub name: String,
    pub path: String,
    pub when: When,
    pub open: bool,
}

/// The song's title and file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SongFileRow {
    pub title: String,
    pub file: Option<String>,
    pub version: String,
    /// What it came back with, until it's saved or gone back from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub came_back: Option<CameBack>,
}

/// What a song was opened with that isn't in the file it was last saved to:
/// everything was kept, and nobody has said yet which is wanted.
/// `project_history.restore_history` goes back to the file (`saved_file`)
/// or to the song as it was here (`step`, `before`), either undone as any
/// step; saving keeps the song as it is now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CameBack {
    /// Changes made here and never saved: when the last was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsaved: Option<When>,
    /// The file was written by something else after its last save here, and
    /// what it changed came in: when it was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outside: Option<When>,
    /// With `outside`: the history's step with the song as it was here
    /// before that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
    /// With both: the version of the song that holds the file as it was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_kept_as: Option<String>,
    /// Written while the song was open, and nothing of it is in the song
    /// yet: saving would take it in beside what's here.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub waiting: bool,
    /// With `waiting`: what the file has otherwise than the song, a line each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub differences: Vec<String>,
}

impl CameBack {
    /// Whether two people's, or one person's two, versions of the song met:
    /// somebody has to say which is wanted.
    pub fn is_a_question(&self) -> bool {
        self.waiting || (self.unsaved.is_some() && self.outside.is_some())
    }
}

/// What [`ProjectFile::answer`] gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectFileAnswer {
    Versions {
        versions: Vec<VersionRow>,
        /// Absent with no song or no file.
        unsaved: Option<bool>,
    },
    Recent(Vec<RecentSong>),
    Opening(Opening),
    SongFile(Option<SongFileRow>),
}

/// Why a file action was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ProjectFileError {
    #[error("no song is open")]
    NoSong,
    #[error("the song hasn't been saved yet: save it with `to` first")]
    Untitled,
    #[error("open a version by `name` or a song by `path`, one of the two")]
    OpenWhat,
    #[error("the song has no version called {name:?}")]
    NoSuchVersion { name: String },
    #[error("the song already has a version called {name:?}")]
    VersionExists { name: String },
    #[error("a version needs a name")]
    NoName,
    #[error("say how many to keep (`keep`) or how old to let go (`older_than_days`)")]
    PruneByWhat,
    #[error("{text:?}: a section is its kind, then its bars (`Verse 8`), a bar at the least")]
    NotASection { text: String },
    #[error("{tempo} bpm is outside 20 to 400")]
    TempoOutOfRange { tempo: f64 },
    #[error("a form is for an empty song, not one made from a file")]
    FormFromFile,
    #[error("there's no template called {name:?}")]
    NoSuchTemplate { name: String },
    #[error("{path} is already there: open it, or save the new one elsewhere")]
    AlreadyThere { path: String },
    #[error(
        "{path} is in the folder of the song {song:?}, and a folder opens as its one song: put it in a folder of its own (`project_file.open_as_its_own_song` opens a copy of it in one)"
    )]
    InAnotherSongsFolder { path: String, song: String },
    #[error("{path} couldn't be read or written: {why}")]
    Disk { path: String, why: String },
    /// What this store can't do yet, and what it waits on.
    #[error("not yet: {why}")]
    NotYet { why: String },
    #[error(
        "{path} is a song old Studio saved ({format}): import it into a new session folder with `import_old_session` (the old song is left as it is)"
    )]
    OldSession { path: String, format: String },
    #[error("the copy {path:?} can't be brought in: {why}")]
    CopyRefused { path: String, why: String },
    #[error("import from an old song or a recorded show (`from`) into a new session folder (`to`), both")]
    ImportWhere,
}

/// What a file action came to, besides the files it changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "done", rename_all = "snake_case")]
pub enum FileDone {
    /// Done: a song made or opened, a checkpoint forked.
    Done,
    /// Saved, to this file.
    Saved {
        path: String,
    },
    Backup(BackupReport),
    Pruned(Pruned),
    Checked(SavedCheck),
    Compared(CopyCompared),
    Merged(CopyMerged),
    Imported(ImportReport),
}

/// The song's files as a store keeps them: each action checked by
/// [`ProjectFile::apply`], then the disk work done, and the reads.
/// `project-file-fake` keeps them in memory; `session-history` in the
/// session folder.
#[architect::service(fake)]
pub trait ProjectFiles {
    /// Do `action` at `now`.
    fn run(&self, action: ProjectFileAction, now: When) -> Result<FileDone, ProjectFileError>;

    /// What a reader asked for.
    fn read(&self, query: ProjectFileQuery) -> ProjectFileAnswer;
}

/// The JSON Schema of [`ProjectFileAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(ProjectFileAction)
}

/// The JSON Schema of [`ProjectFileQuery`].
pub fn query_schema() -> schemars::Schema {
    schemars::schema_for!(ProjectFileQuery)
}

#[cfg(test)]
mod tests;
