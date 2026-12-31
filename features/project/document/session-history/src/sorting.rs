//! A song that has another mixed into it ([`LoroProject::holds_another`]),
//! sorted out into a new folder: its history's changes put together again in
//! the order they came, without those that brought another song. The song
//! itself is only read.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use project::ProjectState;
use sync::{SharedDocument as _, Update};

use crate::store::{Store, StoreError};
use crate::{HISTORY, LoroProject, SessionHistory, fresh_peer};

/// Why a song wasn't sorted out. Nothing was changed.
#[derive(Debug, thiserror::Error)]
pub enum SortError {
    #[error("{} holds something already: name a new folder", .0.display())]
    NotNew(PathBuf),
    #[error("{} is in the song's own folder", .0.display())]
    Inside(PathBuf),
    #[error("{}: {why}", .path.display())]
    File { path: PathBuf, why: std::io::Error },
    #[error(transparent)]
    History(#[from] StoreError),
    #[error("its history was shortened: what came first can't be told from what was mixed in")]
    Shortened,
    #[error("its history doesn't read: {0}")]
    NotAHistory(String),
    #[error("the text to compare with doesn't read: {0}")]
    Text(String),
    #[error("it couldn't be saved: {0}")]
    NotSaved(String),
}

/// How much is in a song.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Much {
    pub tracks: usize,
    pub items: usize,
}

impl Much {
    fn of(state: &ProjectState) -> Much {
        Much {
            tracks: state.tracks.len(),
            items: state.items.all().len(),
        }
    }
}

/// What sorting a song out came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortedOut {
    pub mixed: Much,
    pub sorted: Much,
    /// Changes put in.
    pub kept: usize,
    /// The size in bytes of each change left out for bringing another song.
    pub others: Vec<usize>,
    /// Changes that did nothing without those: made to what they brought.
    pub resting: usize,
    /// In how many actions it differs from the text it was compared with.
    pub differs: Option<usize>,
}

impl fmt::Display for SortedOut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "as it was:  {} tracks, {} items", self.mixed.tracks, self.mixed.items)?;
        writeln!(f, "sorted out: {} tracks, {} items", self.sorted.tracks, self.sorted.items)?;
        writeln!(f, "changes put in: {}", self.kept)?;
        writeln!(f, "left out, for they began another song (bytes): {:?}", self.others)?;
        writeln!(f, "left out, for they rest on those: {}", self.resting)?;
        match self.differs {
            Some(differs) => write!(f, "differs from the text given in {differs} places"),
            None => write!(f, "not compared with a text: none was given"),
        }
    }
}

/// The song in the folder `song` put together again in the new folder `to`,
/// and compared with the session text `text`, if any (an older copy of the
/// song's). Its media stays where it is. Not while the song is open.
///
/// The first song in the history is the one that's kept.
///
/// # Errors
///
/// [`SortError`]: `to` isn't new, or the history doesn't say.
pub fn sort_out(song: &Path, to: &Path, text: Option<&Path>) -> Result<SortedOut, SortError> {
    let text = text.map(|path| fs::read_to_string(path).map_err(file(path))).transpose()?;
    let rows = rows(song, to)?;
    let mixed = LoroProject::restore(fresh_peer(), &rows).map_err(|why| SortError::NotAHistory(why.to_string()))?;
    let mut sorted = LoroProject::new(fresh_peer());
    let (mut kept, mut others, mut resting) = (Vec::new(), Vec::new(), 0);
    for row in rows {
        if !sorted.begun().is_empty() && !sorted.begun().begins(&row).authors.is_empty() {
            others.push(row.len());
            continue;
        }
        let before = sorted.version();
        sorted
            .receive(std::slice::from_ref(&row))
            .map_err(|_| SortError::NotAHistory("a change in it isn't one".into()))?;
        if sorted.is_at(&before) {
            resting += 1;
        } else {
            kept.push(Update(row));
        }
    }
    let state = sorted.state();
    let differs = text
        .map(|text| session_text::import(&text, &state).map(|actions| actions.len()))
        .transpose()
        .map_err(|why| SortError::Text(why.to_string()))?;
    let count = kept.len();
    let saved = SessionHistory::new(fresh_peer());
    saved.create(to).map_err(|why| SortError::NotSaved(why.to_string()))?;
    saved.receive(kept).map_err(|why| SortError::NotSaved(why.to_string()))?;
    saved.save().map_err(|why| SortError::NotSaved(why.to_string()))?;
    saved.finish();
    Ok(SortedOut {
        mixed: Much::of(&mixed.state()),
        sorted: Much::of(&state),
        kept: count,
        others,
        resting,
        differs,
    })
}

fn file(path: &Path) -> impl FnOnce(std::io::Error) -> SortError + '_ {
    |why| SortError::File { path: path.into(), why }
}

/// The history's changes in the order they came, read from a copy in `to`:
/// opening a history writes to it.
fn rows(song: &Path, to: &Path) -> Result<Vec<Vec<u8>>, SortError> {
    if to.exists() && fs::read_dir(to).map_err(file(to))?.next().is_some() {
        return Err(SortError::NotNew(to.into()));
    }
    let song = fs::canonicalize(song).map_err(file(song))?;
    // `to` isn't there yet, and what it's in may be reached by a link.
    let within = std::path::absolute(to).map_err(file(to))?;
    let there = within.ancestors().find_map(|folder| fs::canonicalize(folder).ok());
    if there.unwrap_or(within).starts_with(&song) {
        return Err(SortError::Inside(to.into()));
    }
    // First, so a song without a history leaves no folder behind.
    fs::metadata(song.join(HISTORY)).map_err(file(&song.join(HISTORY)))?;
    let reading = to.join("reading");
    fs::create_dir_all(&reading).map_err(file(&reading))?;
    let read = read(&song, &reading);
    fs::remove_dir_all(&reading).map_err(file(&reading))?;
    if read.is_err() {
        // Ours, and empty again.
        let _ = fs::remove_dir(to);
    }
    read
}

fn read(song: &Path, reading: &Path) -> Result<Vec<Vec<u8>>, SortError> {
    // The history and what's beside it: what was written last may be there.
    for entry in fs::read_dir(song).map_err(file(song))? {
        let entry = entry.map_err(file(song))?;
        if entry.file_name().to_string_lossy().starts_with(HISTORY) {
            fs::copy(entry.path(), reading.join(entry.file_name())).map_err(file(&entry.path()))?;
        }
    }
    let store = Store::open(&reading.join(HISTORY))?;
    let all = store.without_snapshot(store.last_update()?)?;
    all.map(crate::store::Stored::all).ok_or(SortError::Shortened)
}
