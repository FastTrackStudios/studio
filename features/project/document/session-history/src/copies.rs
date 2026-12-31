//! Another copy of the song open: worked on elsewhere, for days perhaps, and
//! brought back. It's looked at first ([`SessionHistory::look_at_copy`]),
//! what it would do to the song here said, and only then taken in
//! ([`SessionHistory::take_copy`]). The copy itself is never changed.
//!
//! - A folder copied whole has the song's own history in it. What was done
//!   in it comes in as it would have over a session: each change once, under
//!   its own name, however often the copy is brought in again.
//! - Whoever adds a track or an item takes the next free number, so two
//!   copies apart give one number to two things. Both are kept: the copy's
//!   under the number it has there, the song's under a new one. A third copy
//!   that still has it under the old one can bring in whatever else was done
//!   in it; what was done to that very thing would land on the other, so
//!   that is refused ([`CopyError::Renumbered`]).
//! - A copy saved from the song (`Mix two/Mix two.session`) begins a history
//!   of its own with the song as it was then. What each did since is put
//!   together from there, field by field, and done here as one step. What
//!   the copy was as it was last taken in is kept, and the next time goes on
//!   from that.
//!
//! Sound recorded in the copy comes along: a file whose name is taken here by
//! another gets a name of its own.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Component, Path, PathBuf},
};

use item::ItemId;
use project::{ProjectAction, ProjectState};
use project_file::When;
use session_text::{Part, digest};
use track::TrackId;

use crate::{
    HISTORY, Inner, LoroProject, SessionHistory, Store, StoreError, fresh_peer, hash_of,
    own_file::of_path,
    shown,
    store::{StoreResult, Stored},
};

/// Why a copy can't be brought in.
#[derive(Debug, thiserror::Error)]
pub enum CopyError {
    #[error("no song is open to bring it into")]
    NoSong,
    #[error("it's the song that is open")]
    SameSong,
    #[error("there's no song in {path}")]
    NoSuchSong { path: String },
    #[error("it has no history, so what was done in it can't be told from what was done here: open it as its own song")]
    NoHistory,
    #[error("it isn't a copy of this song: nothing in it began in this one")]
    NotACopy,
    #[error("it was changed since it was looked at: look again")]
    Changed,
    #[error("{name} was changed in it, and has another number in this song since a copy was brought in: open it as its own song")]
    Renumbered { name: String },
    #[error("it was changed by a newer version of the app: update this one first")]
    TooNew,
    #[error("its history doesn't read: {why}")]
    Unread { why: String },
    #[error("{path}: {why}")]
    File { path: String, why: io::Error },
    #[error("what it changed was refused: {why}")]
    Refused { why: String },
    #[error("this song's history can't be written: {why}")]
    Unwritten { why: String },
}

/// A copy of the song, looked at: nothing here has changed.
#[derive(Debug)]
pub struct AnotherCopy {
    folder: PathBuf,
    /// The song here as it was looked at, and its version.
    ours: ProjectState,
    at: Vec<u8>,
    /// What both began from, the last time they were one.
    base: ProjectState,
    theirs: ProjectState,
    their_version: Vec<u8>,
    both: ProjectState,
    how: How,
    /// How many steps were made in it since, and the first and last of them.
    pub steps: usize,
    pub since: Option<When>,
    pub until: Option<When>,
}

/// A track or an item of the song given a new number as a copy came in: a
/// copy without the version `since` has it under the old one. The one that
/// came in, as it was `with` then, has what took the number.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Moved {
    is_track: bool,
    from: u64,
    since: Vec<u8>,
    with: Vec<u8>,
}

/// The `meta` row with everything [`Moved`], oldest first.
const MOVED: &str = "copies moved";

/// The `meta` row with how much was [`Moved`] as the copy begun by `author`
/// was last taken in.
fn moved_by(author: u64) -> String {
    format!("copy {author:x} moved")
}

/// How a copy goes with the song.
#[derive(Debug)]
enum How {
    /// One history: the changes the song hasn't.
    Shared(Option<Vec<u8>>),
    /// One of its own, begun by this author.
    Apart(u64),
}

/// A copy taken in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TakenCopy {
    /// The history's step with the song as it was before.
    pub before: u64,
    /// How many sound files came with it.
    pub media: usize,
}

impl AnotherCopy {
    /// The song here, and as it would be with the copy taken in.
    #[must_use]
    pub fn here_and_both(&self) -> (&ProjectState, &ProjectState) {
        (&self.ours, &self.both)
    }

    /// What the song was when they were last one, as it is here, and as the
    /// copy has it: what each did is told from these.
    #[must_use]
    pub fn three_ways(&self) -> (&ProjectState, &ProjectState, &ProjectState) {
        (&self.base, &self.ours, &self.theirs)
    }

    /// Whether taking it in would change nothing.
    #[must_use]
    pub fn is_nothing_new(&self) -> bool {
        self.ours == self.both
    }

    /// The copy as it was looked at, by what it says: another once it's
    /// changed.
    #[must_use]
    pub fn seen(&self) -> String {
        hash_of(&session_text::to_text(&self.theirs))
    }
}

/// The `meta` row with a copy as it was last taken in, by who began it.
fn last_of(author: u64) -> String {
    format!("copy {author:x}")
}

/// What's read of a copy's history.
struct Read {
    doc: LoroProject,
    /// As it was when its history began.
    first: Option<LoroProject>,
}

fn restored(stored: Stored) -> Result<LoroProject, CopyError> {
    LoroProject::restore(fresh_peer(), &stored.all()).map_err(|why| CopyError::Unread { why: why.to_string() })
}

fn unread(why: StoreError) -> CopyError {
    CopyError::Unread { why: why.to_string() }
}

/// The document as `store` first had it.
fn first_of(store: &Store) -> StoreResult<Option<Stored>> {
    match store.first_save_point()? {
        Some(upto) => store.load_upto(upto),
        None => Ok(None),
    }
}

fn read(folder: &Path) -> Result<Read, CopyError> {
    let history = folder.join(HISTORY);
    if !folder.is_dir() {
        return Err(CopyError::NoSuchSong { path: shown(folder) });
    }
    if !history.is_file() {
        return Err(if crate::song_file(folder).is_file() {
            CopyError::NoHistory
        } else {
            CopyError::NoSuchSong { path: shown(folder) }
        });
    }
    let store = Store::open(&history).map_err(unread)?;
    let doc = restored(store.load().map_err(unread)?)?;
    if doc.newer().is_some() {
        return Err(CopyError::TooNew);
    }
    let first = first_of(&store).map_err(unread)?.map(restored).transpose()?;
    Ok(Read { doc, first })
}

/// How far `base` is from both: less, the later they were one.
fn apart(base: &ProjectState, ours: &ProjectState, theirs: &ProjectState) -> usize {
    session_text::changes(base, ours).len() + session_text::changes(base, theirs).len()
}

/// Whether `one` and `other` have a track or an item in common.
fn is_kin(one: &ProjectState, other: &ProjectState) -> bool {
    one.tracks.all().iter().any(|track| other.tracks.get(track.id).is_some())
        || one.items.all().iter().any(|item| other.items.get(item.id).is_some())
}

/// The numbers `ours` and `theirs` both gave to something new.
fn given_twice(base: &ProjectState, ours: &ProjectState, theirs: &ProjectState) -> Vec<(bool, u64)> {
    let track = |song: &ProjectState, id| song.tracks.get(id).cloned();
    let item = |song: &ProjectState, id| song.items.get(id).cloned();
    let tracks = theirs.tracks.all().iter().map(|track| track.id).filter(|id| {
        let (here, there) = (track(ours, *id), track(theirs, *id));
        base.tracks.get(*id).is_none() && here.is_some() && here != there
    });
    let items = theirs.items.all().iter().map(|item| item.id).filter(|id| {
        let (here, there) = (item(ours, *id), item(theirs, *id));
        base.items.get(*id).is_none() && here.is_some() && here != there
    });
    tracks.map(|id| (true, id.0)).chain(items.map(|id| (false, id.0))).collect()
}

/// What the copy did since `base` to something the song has had under another
/// number `since`: it would be done to something else here.
fn check_moved<'a>(moved: impl IntoIterator<Item = &'a Moved>, base: &ProjectState, theirs: &ProjectState) -> Result<(), CopyError> {
    let mut differing = None;
    for one in moved {
        let name = if one.is_track {
            let id = TrackId(one.from);
            let parts = differing.get_or_insert_with(|| digest(base).differing(&digest(theirs)));
            base.tracks
                .get(id)
                .filter(|_| parts.contains(&Part::Track(id)))
                .map(|track| format!("the track {}", track.name))
        } else {
            let id = ItemId(one.from);
            base.items
                .get(id)
                .filter(|item| theirs.items.get(id) != Some(item))
                .map(|_| "a clip".to_owned())
        };
        if let Some(name) = name {
            return Err(CopyError::Renumbered { name });
        }
    }
    Ok(())
}

/// `base` with what both sides did alike since: done already, it's nothing
/// either has over the other, and isn't there twice.
fn with_what_both_did(base: ProjectState, ours: &ProjectState, theirs: &ProjectState) -> ProjectState {
    let done_there = session_text::changes(&base, theirs);
    let alike: Vec<ProjectAction> = session_text::changes(&base, ours)
        .into_iter()
        .filter(|action| done_there.contains(action))
        .collect();
    base.apply_all(&alike).unwrap_or(base)
}

fn times(steps: &[loro_project::DocumentStep]) -> (Option<When>, Option<When>) {
    let when = || steps.iter().map(|step| step.when);
    (when().min().map(When), when().max().map(When))
}

impl SessionHistory {
    /// Look at the copy of the song open that's in the folder (or the text)
    /// at `path`. Reads a whole song and puts two together: on a thread that
    /// can wait. The song open isn't held meanwhile.
    ///
    /// # Errors
    ///
    /// It isn't a copy of this song, or doesn't read.
    pub fn look_at_copy(&self, path: &Path) -> Result<AnotherCopy, CopyError> {
        let (folder, _) = of_path(path);
        let (own, mine, at, ours, first) = {
            let inner = self.inner();
            let own = inner.folder.as_ref().ok_or(CopyError::NoSong)?;
            let first = first_of(own.store.store()).map_err(unread)?;
            (
                own.path.clone(),
                inner.doc.snapshot(),
                inner.doc.version(),
                inner.doc.state(),
                first,
            )
        };
        let whole = |folder: &Path| fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
        if whole(folder) == whole(&own) {
            return Err(CopyError::SameSong);
        }
        let Read {
            doc: copy,
            first: their_first,
        } = read(folder)?;
        let theirs = copy.state();
        let mut here = LoroProject::restore(fresh_peer(), &[mine]).map_err(|why| CopyError::Unread { why: why.to_string() })?;
        let looked = |base, both, how, steps: Vec<loro_project::DocumentStep>| {
            let (since, until) = times(&steps);
            AnotherCopy {
                folder: folder.to_path_buf(),
                ours: ours.clone(),
                at: at.clone(),
                base,
                theirs: theirs.clone(),
                their_version: copy.version(),
                both,
                how,
                steps: steps.len(),
                since,
                until,
            }
        };
        if let Some(met) = here.met(&copy.version()) {
            if copy.is_folded_past(&at) {
                return Err(CopyError::NoHistory);
            }
            let base = here.state_at(&met).ok_or(CopyError::NoHistory)?;
            let steps = copy.steps_since(&at).unwrap_or_default();
            let update = copy.updates_since(&at).ok().flatten();
            let was_mixed = here.holds_another();
            if let Some(update) = &update {
                here.receive(std::slice::from_ref(update)).map_err(|_| CopyError::Unread {
                    why: "its changes aren't changes of this song".into(),
                })?;
            }
            // What another song mixed into it would bring is no change of this one.
            if !was_mixed && here.holds_another() {
                return Err(CopyError::NotACopy);
            }
            check_moved(
                self.moved()?
                    .iter()
                    .filter(|one| !LoroProject::covers(&met, &one.since) && !LoroProject::covers(&met, &one.with)),
                &base,
                &theirs,
            )?;
            // Told from the three, not read from the document: a number both
            // gave something new keeps only one of the two there.
            let both = match &update {
                Some(_) => loro_project::merged_with_theirs_first(&base, &ours, &theirs),
                None => ours.clone(),
            };
            return Ok(looked(base, both, How::Shared(update), steps));
        }
        let their_first = their_first.ok_or(CopyError::NoHistory)?;
        let author = their_first.first_author().ok_or(CopyError::NoHistory)?;
        let last = self.last_taken(author)?;
        let begun = their_first.state();
        if last.is_none() && !is_kin(&begun, &ours) {
            return Err(CopyError::NotACopy);
        }
        if let Some((last, known)) = &last {
            check_moved(self.moved()?.iter().skip(*known), last, &theirs)?;
        }
        let base = match last.map(|(last, _)| last) {
            Some(last) => last,
            // The copy began as the song here was, or the song here as the
            // copy was: whichever they were both closer to.
            None => match first.map(restored).transpose()?.map(|first| first.state()) {
                Some(mine) if is_kin(&mine, &theirs) && apart(&mine, &ours, &theirs) < apart(&begun, &ours, &theirs) => mine,
                _ => begun,
            },
        };
        let since = with_what_both_did(base, &ours, &theirs);
        let both = loro_project::merged_with_theirs_first(&since, &ours, &theirs);
        let steps = copy.steps_since(&their_first.version()).unwrap_or_default();
        Ok(looked(since, both, How::Apart(author), steps))
    }

    /// All that got a new number as a copy came in.
    fn moved(&self) -> Result<Vec<Moved>, CopyError> {
        let inner = self.inner();
        let store = inner.folder.as_ref().ok_or(CopyError::NoSong)?.store.store();
        Ok(store.meta(MOVED).map_err(unread)?.map_or_else(Vec::new, |text| read_moved(&text)))
    }

    /// The copy begun by `author` as it was when it was last taken in here,
    /// and how much had been [`Moved`] by then.
    fn last_taken(&self, author: u64) -> Result<Option<(ProjectState, usize)>, CopyError> {
        let inner = self.inner();
        let store = inner.folder.as_ref().ok_or(CopyError::NoSong)?.store.store();
        let text = store.meta(&last_of(author)).map_err(unread)?;
        let known = store.meta(&moved_by(author)).map_err(unread)?;
        let known = known.and_then(|known| known.parse().ok()).unwrap_or_default();
        Ok(text.and_then(|text| session_text::from_text(&text).ok()).map(|last| (last, known)))
    }

    /// Take in the copy at `path`, `seen` as it was looked at when somebody
    /// did ([`AnotherCopy::seen`]). The song as it was is a step of its
    /// history to go back to. A copy with nothing new changes nothing.
    ///
    /// # Errors
    ///
    /// As [`look_at_copy`](Self::look_at_copy), the copy was changed since
    /// it was `seen`, or its sound couldn't be copied: then nothing changed.
    pub fn take_copy(&self, path: &Path, seen: Option<&str>) -> Result<TakenCopy, CopyError> {
        loop {
            let copy = self.look_at_copy(path)?;
            if seen.is_some_and(|seen| seen != copy.seen()) {
                return Err(CopyError::Changed);
            }
            let own = self.folder().ok_or(CopyError::NoSong)?;
            let (media, named) = bring_media(&copy, &own)?;
            let mut inner = self.inner();
            if inner.folder.is_none() {
                return Err(CopyError::NoSong);
            }
            // Edited while it was looked at: looked at again.
            if !inner.doc.is_at(&copy.at) {
                continue;
            }
            let before = inner.take_copy(copy, &named)?;
            drop(inner);
            self.changed();
            return Ok(TakenCopy { before, media });
        }
    }
}

impl Inner {
    fn take_copy(&mut self, copy: AnotherCopy, named: &[ProjectAction]) -> Result<u64, CopyError> {
        let refused = |why: String| CopyError::Refused { why };
        let before = self.doc.version();
        let both = copy.both.apply_all(named).map_err(|why| refused(why.to_string()))?;
        self.about_to_change();
        match &copy.how {
            How::Shared(update) => {
                if let Some(update) = update {
                    self.doc
                        .receive(std::slice::from_ref(update))
                        .map_err(|_| refused("its changes don't read".into()))?;
                }
                let actions = session_text::changes(&self.doc.state(), &both);
                if !actions.is_empty() {
                    self.doc.mend(&actions).map_err(|why| refused(why.to_string()))?;
                }
            }
            How::Apart(_) => {
                let actions = session_text::changes(&copy.ours, &both);
                if !actions.is_empty() {
                    self.doc.execute_all(&actions).map_err(|why| refused(why.to_string()))?;
                }
            }
        }
        self.keep();
        let step = self.keep_two_steps(before, "As it was here", "Another copy of the song came in");
        let since = self.doc.version();
        let moved: Vec<Moved> = given_twice(&copy.base, &copy.ours, &copy.theirs)
            .into_iter()
            .map(|(is_track, from)| Moved {
                is_track,
                from,
                since: since.clone(),
                with: copy.their_version.clone(),
            })
            .collect();
        let taken = match copy.how {
            How::Apart(author) => Some((author, session_text::to_text(&copy.theirs))),
            How::Shared(_) => None,
        };
        if let Some(folder) = &self.folder {
            folder.store.write_until_done("the copy taken in", move |store| {
                // Asked again if the disk said no: what's there already isn't
                // added twice.
                let mut all = store.meta(MOVED)?.map_or_else(Vec::new, |text| read_moved(&text));
                let new: Vec<Moved> = moved.iter().filter(|one| !all.contains(one)).cloned().collect();
                if !new.is_empty() {
                    all.extend(new);
                    store.set_meta(MOVED, &serde_json::to_string(&all).expect("numbers and bytes write"))?;
                }
                if let Some((author, text)) = &taken {
                    store.set_meta(&last_of(*author), text)?;
                    store.set_meta(&moved_by(*author), &all.len().to_string())?;
                }
                Ok(())
            });
        }
        match &self.folder {
            Some(folder) => folder.check().map_err(|why| CopyError::Unwritten { why: why.to_string() })?,
            None => return Err(CopyError::NoSong),
        }
        Ok(step)
    }
}

fn read_moved(text: &str) -> Vec<Moved> {
    serde_json::from_str(text).unwrap_or_default()
}

/// Where a source named from a song's folder is, when it's in that folder.
fn inside(source: &str) -> Option<&Path> {
    let path = Path::new(source);
    let is_inside = !source.is_empty() && path.components().all(|part| matches!(part, Component::Normal(_)));
    is_inside.then_some(path)
}

/// The sound of what's new in the song with `copy`, copied from its folder to
/// `own`: how many files, and what plays one under another name since another
/// file here has that.
fn bring_media(copy: &AnotherCopy, own: &Path) -> Result<(usize, Vec<ProjectAction>), CopyError> {
    let mut brought: BTreeMap<&str, PathBuf> = BTreeMap::new();
    let mut named = Vec::new();
    for item in copy.both.items.all() {
        let was = copy.ours.items.get(item.id);
        if was == Some(item) {
            continue;
        }
        // What it played here before is this song's file, whatever the copy has.
        let had: BTreeSet<&str> = audio_item::sources(was).collect();
        for source in audio_item::sources([item]).filter(|source| !had.contains(source)) {
            let Some(name) = inside(source).filter(|_| !brought.contains_key(source)) else {
                continue;
            };
            let theirs = copy.folder.join(name);
            // Missing there too: it's said here as it was there.
            if !theirs.is_file() {
                continue;
            }
            let failed = |why| CopyError::File { path: shown(&theirs), why };
            let ours = own.join(name);
            let to = match ours.exists() {
                true if is_same(&theirs, &ours).map_err(failed)? => continue,
                true => free(own, name),
                false => name.to_path_buf(),
            };
            bring(&theirs, &own.join(&to)).map_err(failed)?;
            brought.insert(source, to);
        }
        let other_name = |source: &str| {
            let to = brought.get(source).filter(|to| !had.contains(source) && **to != Path::new(source));
            to.map(|to| to.to_string_lossy().into_owned())
        };
        named.extend(audio_item::sources_changed([item], other_name).into_iter().map(ProjectAction::Item));
    }
    Ok((brought.len(), named))
}

/// Whether two files say the same.
fn is_same(one: &Path, other: &Path) -> io::Result<bool> {
    use io::Read as _;
    if fs::metadata(one)?.len() != fs::metadata(other)?.len() {
        return Ok(false);
    }
    let (mut one, mut other) = (io::BufReader::new(fs::File::open(one)?), fs::File::open(other)?);
    let (mut a, mut b) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let read = one.read(&mut a)?;
        if read == 0 {
            return Ok(true);
        }
        other.read_exact(&mut b[..read])?;
        if a[..read] != b[..read] {
            return Ok(false);
        }
    }
}

/// A name beside `name` in `folder` that's free: `Vocal 2.wav`.
fn free(folder: &Path, name: &Path) -> PathBuf {
    let stem = name.file_stem().unwrap_or_default().to_string_lossy();
    let extension = name
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    let mut names = (2..).map(|number| name.with_file_name(format!("{stem} {number}{extension}")));
    names.find(|name| !folder.join(name).exists()).expect("some number is free")
}

/// `from` copied to `to`, there only once it's whole.
fn bring(from: &Path, to: &Path) -> io::Result<()> {
    let folder = to.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let part = folder.join(format!(".{}.part", to.file_name().unwrap_or_default().to_string_lossy()));
    let done = fs::copy(from, &part)
        .and_then(|_| fs::File::open(&part)?.sync_all())
        .and_then(|()| fs::rename(&part, to));
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done
}
