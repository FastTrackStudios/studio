//! Which charts a musician gets for a set, and in what key.
//!
//! Every song has a **master rhythm chart** (`Song::chart`): everyone gets
//! it, in the key the set plays the song in. A song may also have **part
//! charts** (`Song::parts`), each for one seat of the lineup's vocabulary
//! (bass, sax, keys): whoever plays that seat on that song gets it as
//! well, or instead, written in their instrument's key (a B♭ trumpet reads
//! a tone above concert).
//!
//! - [`charts_for`]: one song, for someone on some seats.
//! - [`seats_of`]: the seats someone plays on one entry of a set, from its
//!   lineup (songs-only positions and hand-overs honoured).
//! - [`set_for`]: a whole set, entry by entry, for one person or for
//!   everyone.
//!
//! Pure: what to send is decided here; reading the files and sending them
//! is the caller's.

use people::{PersonKey, SeatId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use setlist::{EntryId, Piece, Setlist};
use song::{Library, PartChart, RelativePath, Song, SongId};
use song_key::Key;
use spelling::KeySignature;

/// Which chart it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChartKind {
    /// The song's own chart, the one everyone reads from.
    MasterRhythm,
    /// The part chart of one seat.
    Part { seat: String },
}

/// One chart someone gets for a song: which, what it's called, where it
/// is, and the key they read it in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChartFor {
    pub kind: ChartKind,
    /// "Master Rhythm", or the seat's name ("Bass", "Sax").
    pub label: String,
    /// The `.kf` file, relative to the song's folder.
    pub chart: RelativePath,
    /// The key the set plays it in: the entry's, else the song's.
    pub concert_key: Option<Key>,
    /// The key the player reads: the concert key moved by the part's
    /// transposition, spelled with the fewest accidentals (the concert
    /// key itself for the master chart and concert parts).
    pub written_key: Option<Key>,
}

/// What one person gets for one entry of a set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SongCharts {
    pub entry: EntryId,
    pub song: SongId,
    /// The song's folder, relative to the songs' root (each chart is
    /// relative to it). None: the song isn't in the library, so there's
    /// nothing to send.
    pub folder: Option<RelativePath>,
    pub charts: Vec<ChartFor>,
}

/// The master rhythm chart's label.
pub const MASTER_RHYTHM: &str = "Master Rhythm";

/// The charts a musician on `seats` gets for `song`, played in
/// `entry_key` (else the song's key): the master rhythm chart, unless
/// every one of their seats has a part chart that comes `instead` of it,
/// then each part chart for those seats, in the song's order. No seats:
/// the master rhythm chart alone. No chart at all: nothing.
pub fn charts_for<S: AsRef<str>>(song: &Song, entry_key: Option<Key>, seats: &[S]) -> Vec<ChartFor> {
    let concert_key = entry_key.or(song.key);
    let theirs: Vec<&PartChart> = song
        .parts
        .iter()
        .filter(|part| seats.iter().any(|seat| seat.as_ref() == part.seat))
        .collect();
    let master = song
        .chart
        .as_ref()
        .filter(|_| !replaces_master(&theirs, seats))
        .map(|chart| master_rhythm(chart, concert_key));
    master
        .into_iter()
        .chain(theirs.into_iter().map(|part| part_chart(part, concert_key)))
        .collect()
}

/// Whether `parts` leave the master rhythm chart out for someone on
/// `seats`: every seat (there being one) has a part that comes instead.
fn replaces_master<S: AsRef<str>>(parts: &[&PartChart], seats: &[S]) -> bool {
    !seats.is_empty()
        && seats
            .iter()
            .all(|seat| parts.iter().any(|part| part.instead && part.seat == seat.as_ref()))
}

fn master_rhythm(chart: &RelativePath, concert_key: Option<Key>) -> ChartFor {
    ChartFor {
        kind: ChartKind::MasterRhythm,
        label: MASTER_RHYTHM.into(),
        chart: chart.clone(),
        concert_key,
        written_key: concert_key,
    }
}

fn part_chart(part: &PartChart, concert_key: Option<Key>) -> ChartFor {
    let semitones = part.written.semitones();
    ChartFor {
        kind: ChartKind::Part { seat: part.seat.clone() },
        label: seat_label(&part.seat),
        chart: part.chart.clone(),
        concert_key,
        written_key: concert_key.map(|key| if semitones == 0 { key } else { transposed(key, semitones) }),
    }
}

/// `key` moved up `semitones`, spelled as a player expects to read it:
/// the signature with the fewest accidentals (E, not F♭; F#, not G♭ on a
/// tie).
#[must_use]
pub fn transposed(key: Key, semitones: i8) -> Key {
    let moved = key.moved(i32::from(semitones));
    Key {
        sharps: KeySignature::fewest(moved.root, moved.minor).sharps() > 0,
        ..moved
    }
}

/// A seat's name from the lineup's vocabulary ("Bass", "Acoustic"), else
/// its id written as words ("Alto-sax": "Alto sax").
pub fn seat_label(seat: &str) -> String {
    match people::seat(&SeatId::new(seat)) {
        Some(known) => known.name,
        None => as_words(seat),
    }
}

fn as_words(id: &str) -> String {
    let spaced = id.replace(['-', '_'], " ");
    let mut chars = spaced.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The seats `person` plays on entry `entry` of `setlist`, from its
/// lineup, each once: positions they hold at that entry (a hand-over
/// honoured), played on that song (a songs-only position honoured).
pub fn seats_of(setlist: &Setlist, entry: EntryId, person: &PersonKey) -> Vec<String> {
    let mut seats: Vec<String> = Vec::new();
    let held = setlist
        .details
        .lineup
        .positions
        .iter()
        .filter(|position| position.holder_on(&setlist.entries, entry) == Some(person));
    for position in held {
        if !seats.contains(&position.seat.0) {
            seats.push(position.seat.0.clone());
        }
    }
    seats
}

/// Everything one person gets for a whole set, song entry by song entry,
/// in running order: their seats' charts on the songs they play, the
/// master rhythm chart on the rest. `person` None: everyone's, the master
/// rhythm chart alone. A song the library doesn't have comes with no
/// charts.
pub fn set_for(setlist: &Setlist, library: &Library, person: Option<&PersonKey>) -> Vec<SongCharts> {
    setlist
        .entries
        .iter()
        .filter_map(|entry| match &entry.piece {
            Piece::Song { song, title, key, .. } => Some((entry.id, song, title, *key)),
            Piece::Section { .. } | Piece::Item { .. } => None,
        })
        .map(|(entry, song, title, key)| {
            let seats = person.map(|person| seats_of(setlist, entry, person)).unwrap_or_default();
            let placed = library.get_or_titled(song, title);
            SongCharts {
                entry,
                song: song.clone(),
                folder: placed.map(|placed| placed.folder.clone()),
                charts: placed.map(|placed| charts_for(&placed.song, key, &seats)).unwrap_or_default(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
