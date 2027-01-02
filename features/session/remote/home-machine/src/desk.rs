//! What the window says to home, and home to it.
//!
//! One stream each way lasts: [`Say`] in order from the window, [`News`] from
//! home as it happens. Whatever wants an answer goes on a stream of its own,
//! an [`Ask`] and its [`Answer`], so a long one holds up nothing.
//!
//! A window never names a file or a folder: it opens what home offered, by
//! the number home gave it, and asks for waveforms by the names the document
//! it already has uses.

use media::{MediaId, MediaPeaks, PeakLevel, PeakPairs};
use mixer::Levels;
use parameters::Address;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use track::TrackId;
use transport::{TransportAction, TransportError, TransportState};

use crate::{
    effects::Reading,
    strips::{NoStrip, StripLine, StripPoint, StripReading},
};

/// The longest an [`Ask`] or a [`Say`] may be, and the longest answer.
pub const MOST_ASKED: usize = 16 * 1024;
pub const MOST_TOLD: usize = 64 * 1024 * 1024;

/// From the window, in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "say", rename_all = "snake_case")]
pub enum Say {
    /// Move the transport: numbered from 1, so the window knows which moves
    /// [`News::Transport`] has in it.
    Move {
        number: u32,
        action: TransportAction,
    },
    /// Measure the master's loudness, true peak and clips afresh.
    MeasureAfresh,
    /// Save the song.
    Save,
    /// A hand on a control as it plays: heard while it moves. What becomes
    /// of it goes in the document, from the window.
    Hand {
        on: Address,
        does: Hand,
    },
    /// A title starts a job. Polls and replies stay on this caller's line.
    Review {
        project: u64,
        title: Option<String>,
        #[serde(default)]
        consent: Option<String>,
    },
    Kit {
        number: u64,
        request: Kit,
    },
    /// The one point this desk's meter card shows, in place of the last;
    /// none once it's closed.
    Strip {
        point: Option<StripPoint>,
    },
    /// Somebody listens there from now on, or no more; none only asks. From
    /// then on this desk is told ([`News::Listening`]), whoever switches it.
    /// Nothing of it ends with this desk's line.
    Listening {
        on: Option<bool>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hand {
    /// This is played in place of what's in the song.
    Holds(f64),
    /// What's in the song is played changed by this: a level times it, a pan
    /// and it.
    Trims(f64),
    LetsGo,
}

/// From home, as it happens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum News {
    /// The transport as it will be once what's been sent is applied, by
    /// home's device clock, which reads `clock` now; the window's moves up to
    /// `done` are in it.
    Transport {
        clock: u64,
        done: u32,
        state: TransportState,
    },
    /// A move wasn't made.
    Refused {
        number: u32,
        why: String,
    },
    /// What the meters read at `clock`: the master, and those tracks whose
    /// levels have changed since the last. `gone` have no meter any more.
    Levels {
        clock: u64,
        master: Levels,
        tracks: Vec<(TrackId, Levels)>,
        gone: Vec<TrackId>,
    },
    /// What's open there.
    Open(Open),
    Review {
        project: u64,
        report: ReviewReport,
    },
    Kit {
        number: u64,
        answer: Result<String, String>,
    },
    /// What the point asked about measures. Only a desk that asked is told,
    /// so one from before this never hears of it.
    Strip {
        point: StripPoint,
        reading: StripReading,
    },
    /// Whether somebody listens there, so that nothing disturbs the sound.
    /// Only a desk that said [`Say::Listening`] is told.
    Listening(Listening),
}

/// Somebody listens there, so that nothing disturbs the sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listening {
    pub on: bool,
    /// This device may switch it: it's one of the owner's.
    pub may: bool,
}

/// Only a single control travels while a finger is down. The document
/// carries the final edit, independently of this line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Kit {
    Sounds,
    Articulations(String),
    Strike {
        block: u64,
        key: u8,
        velocity: u8,
        expected: Option<[u8; 32]>,
    },
    Turn {
        block: u64,
        action: String,
    },
    Release {
        block: u64,
    },
}

pub fn kit_version(state: &str) -> [u8; 32] {
    *blake3::hash(state.as_bytes()).as_bytes()
}

/// One desk's previews. Dropping the line lets go of any unfinished turn.
pub trait KitLine: Send + Sync {
    fn ask(&self, request: Kit) -> Result<String, String>;
}

/// The link is a capability. It must never enter diagnostics.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub enum ReviewReport {
    Folder(String),
    Working(String),
    Ready(String),
    Problem(String),
}

impl std::fmt::Debug for ReviewReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReviewReport")
    }
}

/// What home has open.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Open {
    /// The number it's offered by, and what it's called: none when nothing is.
    pub project: Option<(u64, String)>,
    /// How many tracks and items it has: a window has it all once it has as
    /// many.
    pub holds: (u32, u32),
    /// What's being opened now.
    pub opening: Option<String>,
}

/// What a page that doesn't know better shows after "Opening", for a while.
const LOAD_IT_AGAIN: &str = " again: this page is from before an update, and what was just changed on it wasn't taken. Load it again";

impl Open {
    /// A refresh may be older than the song on the other computer.
    /// Never take a person to an unrelated song on a stale press.
    pub fn for_join(self, expected: Option<u64>) -> Result<Self, String> {
        if expected.is_some_and(|id| self.project.as_ref().is_none_or(|(open, _)| *open != id)) {
            return Err("the song on that computer changed. Choose it again from the list".into());
        }
        Ok(self)
    }

    /// The same for a page that stays on a song that isn't open any more: one
    /// from before 26.12.4 fetches it afresh only when it hears of another
    /// project. Every window is told; those that know this undo it
    /// ([`Open::as_it_is`]).
    #[must_use]
    pub fn for_one_behind(mut self) -> Open {
        if let Some((project, name)) = &mut self.project {
            *project = !*project;
            self.opening = Some(format!("{name}{LOAD_IT_AGAIN}"));
        }
        self
    }

    /// What's open, whether or not it was told [for one
    /// behind](Self::for_one_behind).
    #[must_use]
    pub fn as_it_is(mut self) -> Open {
        if self.opening.as_ref().is_some_and(|opening| opening.ends_with(LOAD_IT_AGAIN)) {
            self.opening = None;
            self.project = self.project.map(|(project, name)| (!project, name));
        }
        self
    }
}

/// From the window, for an answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    Projects,
    /// Open the project home offered as `project`; with `copy`, a copy made
    /// of it first, so the song itself stays as it is.
    Open {
        project: u64,
        copy: bool,
    },
    /// What a recording looks like: roughly, or `fine`ly, which is some
    /// fifteen times as much.
    Peaks {
        media: MediaId,
        fine: bool,
    },
    /// What the effects of these slots show of themselves just now: asked
    /// while they're looked at, for reading one keeps it measuring.
    Effects {
        slots: Vec<u64>,
    },
    /// Make a new song there and open it: called `name`, or as home calls
    /// one without a name when it's empty; at `bpm`, or as a new song is.
    New {
        name: String,
        #[serde(default)]
        bpm: Option<f64>,
    },
    Library,
    Folders,
}

/// Packed, an answer is known by its place here: a new one goes last.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Answer {
    Projects(Vec<Offered>),
    /// It's open.
    Opened(Open),
    /// None when there are none, or not yet.
    Peaks(Option<Peaks>),
    Refused(String),
    Effects(Reading),
    Library(Vec<FlatListing>),
    Folders(Vec<Listing>),
}

/// Basic facts for browsing, without a path, media or document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlatListing {
    pub project: Offered,
    pub song: Option<String>,
    pub revision: Option<u64>,
    pub artist: Option<String>,
    pub open: bool,
}

impl From<FlatListing> for Listing {
    fn from(row: FlatListing) -> Self {
        let FlatListing {
            project,
            song,
            revision,
            artist,
            open,
        } = row;
        Self {
            project,
            song,
            revision,
            artist,
            open,
            folders: vec![],
        }
    }
}

impl From<Listing> for FlatListing {
    fn from(row: Listing) -> Self {
        let Listing {
            project,
            song,
            revision,
            artist,
            open,
            ..
        } = row;
        Self {
            project,
            song,
            revision,
            artist,
            open,
        }
    }
}

/// The current library. The older packed reply must keep its exact row layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    #[serde(default)]
    pub folders: Vec<String>,
    pub project: Offered,
    /// Only an id stored in the song file can match a copy on a different device.
    pub song: Option<String>,
    pub revision: Option<u64>,
    pub artist: Option<String>,
    pub open: bool,
}

impl From<Offered> for Listing {
    fn from(project: Offered) -> Self {
        Self {
            project,
            folders: vec![],
            song: None,
            revision: None,
            artist: None,
            open: false,
        }
    }
}

/// A project at home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offered {
    pub id: u64,
    pub name: String,
    /// When it was last opened or changed, ms since 1970; 0 when unknown.
    pub at_ms: u64,
}

/// The number home offers the project at `path` by: the same each time, and
/// nothing about the path in it.
#[must_use]
pub fn project_id(path: &str) -> u64 {
    let hash = blake3::derive_key("FastTrackStudios Session 2026 a project's number", path.as_bytes());
    u64::from_le_bytes(std::array::from_fn(|n| hash[n]))
}

/// What home does about it: whatever has the engine.
///
/// None of it is asked on a thread that mustn't wait.
pub trait House: Send + Sync + 'static {
    fn kits(&self) -> Option<std::sync::Arc<dyn KitLine>> {
        None
    }
    fn review(&self, _who: &str, _project: u64, _title: Option<String>, _consent: Option<String>) -> ReviewReport {
        ReviewReport::Problem("Open the song in Session on that computer.".into())
    }
    fn projects(&self) -> Vec<Offered>;
    fn library(&self) -> Vec<Listing> {
        self.projects().into_iter().map(Listing::from).collect()
    }
    /// Open one, or a copy of it, and answer once it's open.
    ///
    /// # Errors
    ///
    /// Why not, in words.
    fn open(&self, project: u64, copy: bool) -> Result<Open, String>;
    /// Make a new song and answer once it's open. `name` is as it was typed:
    /// it isn't one for a folder yet.
    ///
    /// # Errors
    ///
    /// Why not, in words.
    fn new_song(&self, name: &str, bpm: Option<f64>) -> Result<Open, String>;
    fn open_now(&self) -> Open;
    /// # Errors
    ///
    /// The transport's own refusal.
    fn make_move(&self, action: TransportAction) -> Result<(), TransportError>;
    /// The device's clock, and the transport with what's been sent in it.
    fn transport(&self) -> (u64, TransportState);
    /// The device's clock, and every meter.
    fn levels(&self) -> (u64, Levels, Vec<(TrackId, Levels)>);
    fn measure_afresh(&self);
    /// Whether somebody listens there, so that nothing disturbs the sound.
    fn listening(&self) -> bool {
        false
    }
    /// The owner listens, or no more, from one of their devices.
    fn listen(&self, _on: bool) {}
    fn save(&self);
    fn hand(&self, on: Address, does: Hand);
    /// The window's gone: whatever its hands held, they don't any more.
    fn hands_off(&self);
    fn peaks(&self, media: &MediaId, fine: bool) -> Option<MediaPeaks>;
    /// The device's clock, and what the effects of `slots` show of
    /// themselves; without those that can't be read just now.
    fn effects(&self, slots: &[u64]) -> Reading;
    /// Measure `point` for as long as what's returned is kept.
    fn strip(&self, _point: StripPoint) -> Box<dyn StripLine> {
        Box::new(NoStrip("No song is open on that computer."))
    }
}

/// Peaks on the way: as the sixteen bits a peak file has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Peaks {
    rate: u32,
    levels: Vec<Level>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Level {
    samples_per_peak: u32,
    channels: u16,
    words: Vec<i16>,
}

impl Peaks {
    /// `peaks` without its finest level, or with it.
    #[must_use]
    pub fn of(peaks: &MediaPeaks, fine: bool) -> Peaks {
        let finest = peaks.levels.iter().map(|level| level.samples_per_peak).min();
        let keep = |level: &&PeakLevel| fine || peaks.levels.len() == 1 || Some(level.samples_per_peak) != finest;
        Peaks {
            rate: peaks.rate,
            levels: peaks.levels.iter().filter(keep).map(Level::of).collect(),
        }
    }

    #[must_use]
    pub fn unpacked(self) -> MediaPeaks {
        MediaPeaks {
            rate: self.rate,
            levels: self
                .levels
                .into_iter()
                .map(|level| PeakLevel {
                    samples_per_peak: level.samples_per_peak,
                    channels: level.channels,
                    pairs: PeakPairs::Words(level.words),
                })
                .collect(),
        }
    }
}

impl Level {
    fn of(level: &PeakLevel) -> Level {
        let words = match &level.pairs {
            PeakPairs::Words(words) => words.clone(),
            PeakPairs::Samples(pairs) => {
                let word = |sample: f32| (sample.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
                pairs.iter().flat_map(|(max, min)| [word(*max), word(*min)]).collect()
            }
        };
        Level {
            samples_per_peak: level.samples_per_peak,
            channels: level.channels,
            words,
        }
    }
}

/// It isn't one of these messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("that machine said something this one doesn't know: are both up to date?")]
pub struct Unknown;

/// [`Say`] and [`Ask`] go as JSON: actions are told apart by name.
#[must_use]
pub fn said(message: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(message).expect("these have only names for keys and finite numbers in range")
}

/// # Errors
///
/// [`Unknown`].
pub fn hear_said<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Unknown> {
    serde_json::from_slice(bytes).map_err(|_| Unknown)
}

/// [`News`] and [`Answer`] are mostly numbers, and go packed.
#[must_use]
pub fn told(message: &impl Serialize) -> Vec<u8> {
    postcard::to_allocvec(message).expect("nothing here has a length postcard can't write")
}

/// # Errors
///
/// [`Unknown`].
pub fn hear_told<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Unknown> {
    postcard::from_bytes(bytes).map_err(|_| Unknown)
}

#[test]
fn a_stale_song_row_cannot_join_the_song_that_replaced_it() {
    let open = Open {
        project: Some((7, "Song".into())),
        ..Default::default()
    };
    assert!(open.clone().for_join(Some(8)).is_err());
    assert!(Open::default().for_join(Some(7)).is_err());
    assert_eq!(open.clone().for_join(Some(7)), Ok(open.clone()));
    assert_eq!(open.clone().for_join(None), Ok(open));
}

#[test]
fn folder_replies_keep_the_flat_library_wire_format() {
    let mut row = Listing::from(Offered {
        id: 1,
        name: "A".into(),
        at_ms: 0,
    });
    row.folders = vec!["Record".into(), "Side".into()];
    let folders = Answer::Folders(vec![row.clone(), row.clone()]);
    assert_eq!(hear_told::<Answer>(&told(&folders)), Ok(folders));
    // Variant five, two old-style rows. An extra field would shift the second row.
    let old = [5, 2, 1, 1, b'A', 0, 0, 0, 0, 0, 1, 1, b'A', 0, 0, 0, 0, 0];
    let flat = Answer::Library(vec![row.clone().into(), row.into()]);
    assert_eq!(told(&flat), old);
    let Answer::Library(rows) = hear_told(&old).unwrap() else {
        panic!()
    };
    assert!(rows.into_iter().map(Listing::from).all(|row| row.folders.is_empty()));
}
