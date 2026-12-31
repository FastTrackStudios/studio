//! Opens old Studio's saved sessions onto the new contracts.
//!
//! [`find`] tells whether a path is an old session (a song folder in one of
//! old Studio's layouts: [`Format`]); [`open`] reads it, every file opened
//! only to be read, and gives back the **project's own actions** that
//! build it from an empty document, as the REAPER import does
//! (`rpp-to-project`). The caller runs them in a new session folder: the
//! old one is never written.
//!
//! The song store's project ([`doc`], [`model`]) is carried by [`carry`]:
//! tracks and folders, each strip, sends and hardware outputs, effects as
//! signal chains (their saved state from the store), envelopes, items and
//! their takes, fixed lanes and comps, tempo and meter, markers and
//! regions, groups, the master and the chart. A Styx folder is the REAPER
//! project it was made from, opened by `rpp-to-project`.
//!
//! What the old session holds that changes what is heard or where the
//! song's parts are, and that the contracts can't hold yet, comes back as
//! a [`NotCarried`] entry. What changes neither (heights, visibility, lane
//! display, the transport's loop and click) is left out without a word.

use std::path::{Component, Path, PathBuf};

use project::ProjectAction;
use serde::Serialize;

pub mod archdoc;
mod carry;
#[allow(
    clippy::chunks_exact_to_as_chunks,
    reason = "ported as is from old Studio, so it reads what it read"
)]
pub mod doc;
pub mod folder;
mod legacy_signal;
pub mod model;
pub mod store;
mod words;

pub use folder::{Format, Found, ReadError, find};

/// An old session, opened.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    /// Which layout it was in.
    pub format: Format,
    /// The song's title, as its store (or Styx folder) is named.
    pub title: String,
    /// The actions that build the project from an empty document. Run as
    /// one step, opening is one undo.
    pub actions: Vec<ProjectAction>,
    /// What it holds that the project can't yet.
    pub not_carried: Vec<NotCarried>,
}

/// One thing in the old session that the project doesn't hold: where it
/// is, and what.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NotCarried {
    pub place: Place,
    pub what: What,
}

/// Where in the old session something is.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "place", rename_all = "snake_case")]
pub enum Place {
    /// The session as a whole: its store, its session document.
    Project,
    /// The master track.
    Master,
    /// A track: its number from the top (the first is 1) and its name.
    Track { track: usize, name: String },
    /// An item: its track's number and name, its take's name, and where it
    /// starts in seconds.
    Item {
        track: usize,
        track_name: String,
        item: String,
        at: f64,
    },
}

/// What isn't carried; in its words, [`std::fmt::Display`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum What {
    /// The store's undo history: the new session starts from one step.
    History { steps: usize },
    /// Branches other than `main` (the store's and the session file's).
    Branches { names: Vec<String> },
    /// A project document of an older schema: what it lacks reads as the
    /// engine's defaults (`session-sync`'s rule).
    OldSchema { schema: i64 },
    /// The session document's own lanes, items and rulers, and its
    /// extensions' state (`ext:<id>`: the cues, the chart's editor…).
    SessionDocument {
        lanes: usize,
        items: usize,
        rulers: usize,
        extensions: Vec<String>,
    },
    /// Take markers (drum hits among them), kept by recording.
    TakeMarkers { count: usize },
    /// State extensions wrote (`ProjExtState`, a track's ext sections) too
    /// large to keep with the song, each as `section/key`.
    ExtState { sections: Vec<String> },
    /// The ruler's named lanes: markers and regions keep their lane number.
    RulerLanes { count: usize },
    /// The global automation override.
    AutomationOverride { mode: String },
    /// The monitoring (control room) effects.
    MonitoringFx { count: usize },
    /// The media bay's own state.
    MediaBay,
    /// The project's play rate.
    PlayRate { rate: f64 },
    /// What recording does (`time_selection`, `item`).
    RecordMode { mode: String },
    /// A track's channel count above two.
    TrackChannels { channels: u32 },
    /// A track's (or a send's) automation mode other than read.
    AutomationMode { mode: String },
    /// A record input the mixer can't name.
    RecordInput { input: String },
    /// An effect whose id names no format a host loads: left out, its
    /// envelopes with it.
    NoHostFormat { name: String, effect: String },
    /// An effect's saved state that the store doesn't hold.
    StateMissing { name: String },
    /// An effect's named config values.
    EffectConfig { name: String, count: usize },
    /// Automation items on an envelope: its own points are kept.
    AutomationItems { count: usize },
    /// An envelope the project has no target for (play rate, pitch, one on
    /// an effect or send that isn't there).
    Envelope { key: String },
    /// Sends to a track that isn't in the session.
    SendNowhere { count: usize },
    /// Sends the routing refuses (they'd feed back, or a value is out of range).
    Feedback { count: usize },
    /// A volume above what a track or an item holds (4, about +12 dB).
    GainClamped { gain: f64 },
    /// Items on a track that isn't in the session.
    ItemsOutsideTracks { count: usize },
    /// An item with nothing the project plays: an empty take (a label), or
    /// a source of a kind it doesn't know.
    NoAudio { source: String },
    /// The source reference was absent. Its timeline item is still visible.
    MissingSource,
    /// A video item's sound: a linked audio item the media store can't
    /// decode from a video file yet.
    VideoSound,
    /// A MIDI or video item's takes beyond the one playing.
    Takes { count: usize },
    /// An audio item's take that isn't audio (MIDI, empty).
    TakeNotAudio { take: String },
    /// A take's own colour.
    TakeColor,
    /// A take's volume envelope (a leveled drum's stroke-by-stroke gain).
    TakeVolume { points: usize },
    /// A take's other envelopes (`pan`, `mute`, `pitch`).
    TakeEnvelopes { kinds: Vec<String> },
    /// A take's stretch algorithm other than the project's.
    StretchMode { mode: u8 },
    /// The item stretches its content with the tempo (`auto_stretch`).
    AutoStretch,
    /// The item's own start offset (`timing.start_offset`).
    StartOffset { seconds: f64 },
    /// A channel mode the audio item doesn't have (reversed stereo).
    ChannelMode { mode: u32 },
    /// MIDI events other than notes and channel messages (note
    /// expression, sysex that isn't one).
    MidiEvents { count: usize },
    /// Its length, offset, rate or fades are outside what an item can be.
    Unplayable { length: f64 },
    /// More than one fixed lane plays: the first is chosen.
    SeveralLanesPlay { count: usize },
    /// A Styx folder edited after it was made: old Studio laid the
    /// manifest's changes over the REAPER project; this opens the project
    /// as it was made.
    StyxEdits,
    /// What the REAPER import of a Styx folder's project lists.
    Reaper { reaper: rpp_to_project::What },
}

/// Opening an old session failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenError {
    #[error("{0} is not an old Studio session")]
    NotAnOldSession(String),
    #[error(transparent)]
    Read(#[from] ReadError),
    #[error("the Styx folder's REAPER project doesn't read: {0}")]
    NotAReaperProject(String),
}

/// Open the old session at `path` (a song folder, or a file or directory
/// in one) for a new session folder at `to`: media paths are written
/// relative to `to` (absolute when they can't be).
///
/// # Errors
/// `path` isn't an old session, or it can't be read.
pub fn open(path: &Path, to: &Path) -> Result<Opened, OpenError> {
    let found = find(path).ok_or_else(|| OpenError::NotAnOldSession(path.display().to_string()))?;
    open_read(&folder::read(&found)?, to)
}

/// [`open`], of an old session read already ([`folder::read`]).
///
/// # Errors
/// A Styx folder's REAPER project doesn't parse.
pub fn open_read(read: &folder::Read, to: &Path) -> Result<Opened, OpenError> {
    let found = &read.found;
    let media = media_base(&found.song, to);
    match &read.source {
        folder::Source::Model(source) => Ok(carry::open(found, source, &media)),
        folder::Source::Rpp(source) => carry::open_rpp(found, source, &media),
    }
}

/// How a media path in the song folder is written from `to`: the song
/// folder relative to `to`, or absolute.
fn media_base(song: &Path, to: &Path) -> PathBuf {
    let absolute = |path: &Path| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let (song, to) = (absolute(song), absolute(to));
    relative(&song, &to).unwrap_or(song)
}

/// `path` relative to `from`, both absolute: `None` across roots.
fn relative(path: &Path, from: &Path) -> Option<PathBuf> {
    fn tidy(path: &Path) -> Vec<Component<'_>> {
        path.components().filter(|part| !matches!(part, Component::CurDir)).collect()
    }
    let (path, from) = (tidy(path), tidy(from));
    if path.first() != from.first() {
        return None;
    }
    let shared = path.iter().zip(&from).take_while(|(a, b)| a == b).count();
    let mut out = PathBuf::new();
    for _ in shared..from.len() {
        out.push("..");
    }
    for part in &path[shared..] {
        out.push(part);
    }
    Some(out)
}

#[derive(Default)]
struct Notes {
    list: Vec<NotCarried>,
}

impl Notes {
    fn add(&mut self, place: &Place, what: What) {
        self.list.push(NotCarried {
            place: place.clone(),
            what,
        });
    }
}

#[cfg(test)]
mod tests {
    mod fixtures;
    mod older;

    use super::relative;
    use std::path::{Path, PathBuf};

    #[test]
    fn a_path_relative_to_another_climbs_to_where_they_share() {
        assert_eq!(
            relative(Path::new("/a/b/Song"), Path::new("/a/c/New")),
            Some(PathBuf::from("../../b/Song"))
        );
        assert_eq!(relative(Path::new("/a/b"), Path::new("/a/b")), Some(PathBuf::new()));
        assert_eq!(relative(Path::new("/a/b/c"), Path::new("/a/b")), Some(PathBuf::from("c")));
    }
}
