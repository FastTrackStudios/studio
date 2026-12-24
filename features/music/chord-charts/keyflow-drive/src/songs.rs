//! The songs of an account: listed, read, made.

use chart::ChartAction;
use drive_access::{DocPath, DriveAccess, DriveError, OrgId};
use project::{ProjectAction, ProjectState};
use tempo_map::TempoAction;

/// Where an org's songs are, in its Drive tree.
pub const SONGS: &str = "Studio/Songs";

/// A song as the folder walk lists it: not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// What it's called: its folder's name.
    pub title: String,
    /// Its session file.
    pub path: DocPath,
    /// The version listed.
    pub hash: Option<String>,
}

/// The song at `path` as this page last read or wrote it: the version
/// ([`Held::hash`]) every write is made over, and the state at that version
/// (what a change made elsewhere is told from).
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub path: DocPath,
    /// Its hash on Drive when read or last written here; none: not on Drive yet.
    pub hash: Option<String>,
    pub state: ProjectState,
}

/// Why a song couldn't be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReadError {
    #[error("{0}")]
    Drive(DriveError),
    #[error("its file isn't text")]
    NotText,
    #[error("it doesn't read as a song: {0}")]
    Unreadable(String),
}

/// Why a song couldn't be made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SongError {
    #[error("a song needs a name")]
    NoName,
    #[error("the chart doesn't make a song: {0}")]
    Chart(String),
}

/// The folder `Studio/Songs/<title>` and its session file inside.
#[must_use]
pub fn session_path(title: &str) -> Option<DocPath> {
    let title = title.trim();
    if title.is_empty() || title.contains(['/', '\\']) || title == "." || title == ".." {
        return None;
    }
    DocPath::new(&format!("{SONGS}/{title}/{title}.session"))
}

/// What a session file's song is called: its folder's name.
#[must_use]
pub fn title_of(path: &DocPath) -> String {
    let mut parts = path.as_str().rsplit('/');
    let file = parts.next().unwrap_or_default();
    parts
        .next()
        .map_or_else(|| file.trim_end_matches(".session").to_owned(), str::to_owned)
}

/// Every song of `org`, by name, none read: the walk of `Studio/Songs` and
/// each song folder's session file. `say` is told how many folders are listed.
///
/// # Errors
///
/// Drive refused or couldn't be reached, or the folder is no folder of songs.
pub async fn list<D: DriveAccess>(drive: &D, org: &OrgId, say: impl Fn(usize)) -> Result<Vec<Listed>, DriveError> {
    let root = DocPath::new(SONGS).expect("Studio/Songs is a path");
    let list = |folder: DocPath| async move { drive.list(org, Some(&folder)).await };
    let files = drive_walk::walk(&list, root, true, say).await?;
    let mut songs: Vec<Listed> = Vec::new();
    for file in files.iter().filter(|file| file.path.as_str().ends_with(".session")) {
        let title = title_of(&file.path);
        let folder = file.path.as_str().rsplit_once('/').map(|(folder, _)| folder);
        // A folder with one session: that one. With several: the one named for the folder.
        let named = file.path.as_str().ends_with(&format!("/{title}.session"));
        let alone = files
            .iter()
            .filter(|other| other.path.as_str().rsplit_once('/').map(|(f, _)| f) == folder && other.path.as_str().ends_with(".session"))
            .count()
            == 1;
        if named || alone {
            songs.push(Listed {
                title,
                path: file.path.clone(),
                hash: file.hash.clone(),
            });
        }
    }
    songs.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok(songs)
}

/// The song at `path`, read, with the version it was read at.
///
/// # Errors
///
/// [`ReadError`]: Drive refused, or the file isn't a song that reads. Nothing
/// is held of one that doesn't, so nothing is ever written over it.
pub async fn read<D: DriveAccess>(drive: &D, org: &OrgId, path: &DocPath) -> Result<Held, ReadError> {
    // Its version first (the listing of its folder says), then what's in it: one
    // written between the two is then a conflict at the next save. The other way
    // round it would be taken for what was read, and written over.
    let folder = path.as_str().rsplit_once('/').and_then(|(folder, _)| DocPath::new(folder));
    let listing = drive.list(org, folder.as_ref()).await.map_err(ReadError::Drive)?;
    let hash = listing
        .entries
        .into_iter()
        .find(|entry| &entry.path == path)
        .and_then(|entry| entry.hash);
    let hash = hash.ok_or_else(|| {
        ReadError::Drive(DriveError::NotFound {
            path: path.as_str().to_owned(),
        })
    })?;
    let bytes = drive.read(org, path).await.map_err(ReadError::Drive)?;
    let text = String::from_utf8(bytes).map_err(|_| ReadError::NotText)?;
    let state = session_text::from_text(&text).map_err(|why| ReadError::Unreadable(why.to_string()))?;
    Ok(Held {
        path: path.clone(),
        hash: Some(hash),
        state,
    })
}

/// A chart made as a song.
#[derive(Debug, Clone, PartialEq)]
pub struct Created {
    pub title: String,
    pub held: Held,
}

/// A new chart as a song called `base`, or `base 2`, `base 3`… when `taken` says
/// its path is: `chart_text` is the Keyflow text it opens on, given the
/// name. The chart is embedded as the typed document. Nothing is written:
/// the first [`save()`] makes the file, and only where none is.
///
/// # Errors
///
/// [`SongError`]: no name, or a chart that doesn't make a song.
pub fn new_song(base: &str, chart_text: impl Fn(&str) -> String, taken: impl Fn(&DocPath) -> bool) -> Result<Created, SongError> {
    let (title, path) = (1..)
        .map(|n| {
            if n == 1 {
                base.trim().to_owned()
            } else {
                format!("{} {n}", base.trim())
            }
        })
        .map(|title| (session_path(&title), title))
        .find_map(|(path, title)| match path {
            None => Some(Err(SongError::NoName)),
            Some(path) => (!taken(&path)).then_some(Ok((title, path))),
        })
        .expect("a name not taken is found")?;
    // The chart laid over an empty song as every chart edit lays it (its
    // sections the song's regions, its chart item, its key) and set as the
    // typed document: what Session opens.
    let text = chart_text(&title);
    // The song plays at the tempo and meter its chart opens in: the chart's header
    // says what it plays at, and a song's tempo is its tempo map's.
    let empty = match chart_apply::layout(&text) {
        Ok(layout) if layout.tempo != ProjectState::default().tempo => ProjectState::default()
            .apply_all(&[ProjectAction::Tempo(TempoAction::ReplaceTempoMap {
                bpm: layout.tempo.bpm,
                signature: layout.tempo.signature,
                points: layout.tempo.points().to_vec(),
            })])
            .map_err(|why| SongError::Chart(why.to_string()))?,
        _ => ProjectState::default(),
    };
    let actions = session_chart::edit(&empty, &ChartAction::SetChartText { text }).map_err(|why| SongError::Chart(why.to_string()))?;
    let state = empty.apply_all(&actions).map_err(|why| SongError::Chart(why.to_string()))?;
    Ok(Created {
        title,
        held: Held { path, hash: None, state },
    })
}
