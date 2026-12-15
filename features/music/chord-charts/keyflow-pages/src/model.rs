//! What Keyflow's screens show, as values: the library a host hands over,
//! what is open, a person's own reading of a chart (part, transpose), a
//! code to join a playing Session by, and where a followed show puts the
//! chart. Pure: the host reads the files and the link; the screens draw
//! these.

use chart::ChartPage;
use chord_chart::{ChartView, Key, NotationSystem};
use tempo_map::TempoMap;

/// The charts a person has: their setlists, each song's charts.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Library {
    pub sets: Vec<Set>,
}

/// One setlist, by the id its file gives it.
#[derive(Debug, Clone, PartialEq)]
pub struct Set {
    pub id: String,
    pub name: String,
    /// When it is, as a person reads it ("Sun 20 Dec"), when it says.
    pub when: Option<String>,
    pub songs: Vec<Song>,
}

/// A song of a set: its entry (what a followed show names), its title and
/// its charts, the master rhythm chart first.
#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    pub entry: u64,
    pub title: String,
    pub charts: Vec<Chart>,
}

/// One chart of a song: what it's called ("Master Rhythm", "Bass"), its
/// Keyflow text, the page drawn from it, and the song's tempo map (where
/// each bar plays, for following).
#[derive(Debug, Clone, PartialEq)]
pub struct Chart {
    pub label: String,
    pub text: String,
    pub page: ChartPage,
    pub tempo: TempoMap,
}

/// What is open: a set, and a song of it, by place.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Open {
    pub set: usize,
    pub song: usize,
}

impl Open {
    /// The next song of the set, staying on the last.
    #[must_use]
    pub fn next(self, library: &Library) -> Open {
        let last = library.sets.get(self.set).map_or(0, |set| set.songs.len().saturating_sub(1));
        Open {
            song: (self.song + 1).min(last),
            ..self
        }
    }

    /// The song before, staying on the first.
    #[must_use]
    pub fn previous(self) -> Open {
        Open {
            song: self.song.saturating_sub(1),
            ..self
        }
    }

    /// The song it names in `library`, if there is one.
    #[must_use]
    pub fn song(self, library: &Library) -> Option<&Song> {
        library.sets.get(self.set)?.songs.get(self.song)
    }
}

/// How far a transpose goes either way, semitones.
pub const TRANSPOSE_MAX: i8 = 11;

/// A person's own reading of the charts: which part and how far it is
/// moved. Theirs alone: never sent to a Session or another reader.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reading {
    /// Semitones from the chart as written, within ±[`TRANSPOSE_MAX`].
    pub transpose: i8,
    /// Which of the song's charts (0: the master rhythm chart).
    pub part: usize,
}

impl Reading {
    /// Moved by `by` semitones, kept within ±[`TRANSPOSE_MAX`].
    #[must_use]
    pub fn transposed(self, by: i8) -> Reading {
        Reading {
            transpose: self.transpose.saturating_add(by).clamp(-TRANSPOSE_MAX, TRANSPOSE_MAX),
            ..self
        }
    }

    /// The chart of `song` this reading shows: its part, else the first.
    #[must_use]
    pub fn chart(self, song: &Song) -> Option<&Chart> {
        song.charts.get(self.part).or_else(|| song.charts.first())
    }
}

/// The major keys by semitone above C, spelled as charts most often are.
const MAJOR: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];
/// The minor keys the same way.
const MINOR: [&str; 12] = ["Cm", "C#m", "Dm", "Ebm", "Em", "Fm", "F#m", "Gm", "G#m", "Am", "Bbm", "Bm"];

/// `key` moved by `by` semitones, spelled with the fewest accidentals.
#[must_use]
pub fn key_moved(key: &Key, by: i8) -> Option<Key> {
    let minor = key.short_name().ends_with('m');
    let at = (i32::from(key.root().semitone) + i32::from(by)).rem_euclid(12);
    let names = if minor { MINOR } else { MAJOR };
    Key::parse(names[usize::try_from(at).ok()?]).ok()
}

/// The key `text` says it is in, if it says.
#[must_use]
pub fn key_of(text: &str) -> Option<Key> {
    keyflow_lang::text::chart::parse_chart(text).ok()?.initial_key
}

/// `text` moved by `by` semitones: every chord and the key line, nothing
/// else. Unchanged when `by` is 0 or the chart has no key to move from (with no key line, the parser infers one from its chords).
#[must_use]
pub fn transposed(text: &str, by: i8) -> String {
    let target = (by != 0).then(|| key_of(text)).flatten().and_then(|key| key_moved(&key, by));
    match target {
        Some(target) => chord_chart::transpose_source(
            text,
            &ChartView {
                target_key: Some(target),
                notation: NotationSystem::AsWritten,
                capo: 0,
            },
        ),
        None => text.to_owned(),
    }
}

/// Where Keyflow joins a playing Session: its show link's address
/// (`host[:port]`) and pass. Read from what Session shows: a link
/// (`keyflow://join?at=…&pass=…`, or the web's
/// `https://keyflow.fasttrackstudio.app/join?at=…&pass=…`) or the two
/// words typed (`stage.local:47711 PASS`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinCode {
    pub address: String,
    pub pass: String,
}

/// Why a join code didn't read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JoinCodeError {
    #[error("paste the code Session shows: its address, then its pass")]
    Incomplete,
}

impl JoinCode {
    /// The code in `typed`.
    ///
    /// # Errors
    /// [`JoinCodeError::Incomplete`] when it has no address or no pass.
    pub fn parse(typed: &str) -> Result<JoinCode, JoinCodeError> {
        let typed = typed.trim();
        let (address, pass) = match typed.split_once('?') {
            Some((_, query)) if typed.contains("://") => (field(query, "at"), field(query, "pass")),
            _ => {
                let mut words = typed.split_whitespace();
                (words.next().map(str::to_owned), words.next().map(str::to_owned))
            }
        };
        match (address, pass) {
            (Some(address), Some(pass)) if !address.is_empty() && !pass.is_empty() => Ok(JoinCode { address, pass }),
            _ => Err(JoinCodeError::Incomplete),
        }
    }

    /// The link Session shares: opens Keyflow and joins.
    #[must_use]
    pub fn link(&self) -> String {
        format!("keyflow://join?at={}&pass={}", self.address, self.pass)
    }
}

/// The value of `name` in a link's query (`a=1&b=2`).
fn field(query: &str, name: &str) -> Option<String> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.to_owned())
}

/// Where a followed show is, as the follower last heard it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Show {
    /// The set playing, by id, when the show says.
    pub setlist: Option<String>,
    /// The entry playing.
    pub entry: Option<u64>,
    /// Seconds into that song, now.
    pub seconds: f64,
    pub playing: bool,
    /// The section there, by name.
    pub section: Option<String>,
}

/// The song a followed show is on, in `library`: the set it names (else
/// any set holding the entry), the song by its entry.
#[must_use]
pub fn followed(library: &Library, show: &Show) -> Option<Open> {
    let entry = show.entry?;
    let holds = |set: &Set| set.songs.iter().position(|song| song.entry == entry);
    let named = show
        .setlist
        .as_deref()
        .and_then(|id| library.sets.iter().position(|set| set.id == id));
    let set = named
        .filter(|at| holds(&library.sets[*at]).is_some())
        .or_else(|| library.sets.iter().position(|set| holds(set).is_some()))?;
    Some(Open {
        set,
        song: holds(&library.sets[set])?,
    })
}

/// How the link to a Session stands, as a person reads it.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Link {
    /// Not joined.
    #[default]
    Off,
    /// Dialled, nothing heard yet.
    Joining { to: String },
    /// Hearing it.
    Up { to: String },
    /// Heard before, quiet now: the chart carries on from the last word.
    Lost { to: String },
    /// The join didn't go: why, in words.
    Failed { to: String, why: String },
}

/// What a host says about following: the link, the show heard, and the
/// sessions offered with one tap (this computer's, the last one joined).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Following {
    pub link: Link,
    pub show: Option<Show>,
    pub offered: Vec<Offer>,
}

/// A Session offered on Home: what it's called and its code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub label: String,
    pub code: JoinCode,
}
