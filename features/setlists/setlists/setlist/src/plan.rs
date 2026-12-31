//! What this date does with a song beyond its key, arrangement and tempo
//! ([`SongPlan`]): what's heard under the band, each seat's rig, its
//! lights, its words, its capo and count-in, and where to hear it; and
//! what a set still needs ([`gaps`]).
//!
//! These are the plan's words, not the engine's: whoever plays the song
//! (the click to in-ears, the rigs, the lights) reads them from the
//! setlist, or from `Followed` as each song comes up. A plan left at its
//! default asks for nothing: the song as its session has it.

use alloc::{string::String, vec::Vec};

use people::SeatId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use song::{Library, RelativePath, SongId, is_id};

use crate::{Entry, EntryId, NotHere, Piece, Setlist, SetlistError};

/// The highest fret a capo goes on.
pub const CAPO_MAX: u8 = 11;
/// The longest count-in, in bars.
pub const COUNT_IN_MAX: u8 = 8;

/// Timing and mastering choices for this occurrence of a song. The
/// session’s inserts are inherited until an album version is saved. Drive and ceiling
/// control the final limiter in the album copy.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct AlbumTrack {
    /// Per-entry Signal chains as preset JSON. Empty inherits the mix.
    pub masters: [String; 2],
    pub version_b: bool,
    /// Output settings of the inactive comparison.
    pub other_drive: Option<i16>,
    pub other_ceiling: Option<i16>,
    pub other_trim: Option<i16>,
    pub gap_ms: u32,
    /// Overlap with the following song instead of a gap.
    pub crossfade_ms: u32,
    /// Attenuation after the master, in tenths of a decibel.
    pub trim_tenths_db: i16,
    pub fade_in_ms: u32,
    pub fade_out_ms: u32,
    pub drive_tenths_db: Option<i16>,
    pub ceiling_tenths_db: Option<i16>,
    pub isrc: String,
}

impl AlbumTrack {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub fn valid(&self) -> bool {
        self.gap_ms <= 600_000
            && self.other_drive.is_none_or(|v| (-120..=240).contains(&v))
            && self.other_ceiling.is_none_or(|v| (-200..=0).contains(&v))
            && self.other_trim.is_none_or(|v| (-960..=0).contains(&v))
            && self.crossfade_ms <= 600_000
            && (self.gap_ms == 0 || self.crossfade_ms == 0)
            && (-960..=0).contains(&self.trim_tenths_db)
            && self.fade_in_ms <= 600_000
            && self.fade_out_ms <= 600_000
            && self.drive_tenths_db.is_none_or(|db| (-120..=240).contains(&db))
            && self.ceiling_tenths_db.is_none_or(|db| (-200..=0).contains(&db))
            && (self.isrc.is_empty()
                || (self.isrc.len() == 12
                    && self.isrc.bytes().enumerate().all(|(i, c)| match i {
                        0..=1 => c.is_ascii_uppercase(),
                        2..=4 => c.is_ascii_uppercase() || c.is_ascii_digit(),
                        _ => c.is_ascii_digit(),
                    })))
    }
}

/// This date's choices for one song.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct SongPlan {
    #[serde(default, skip_serializing_if = "AlbumTrack::is_default")]
    pub album: AlbumTrack,
    #[serde(default)]
    pub hears: Hears,
    /// The rig each seat plays it on, a seat once; a seat not here uses
    /// what the song has.
    #[serde(default)]
    pub rigs: Vec<SeatRig>,
    #[serde(default)]
    pub show: ShowChoice,
    #[serde(default)]
    pub words: Words,
    /// The guitars' capo, by fret (0: none). Two that differ say so in
    /// their positions' notes.
    #[serde(default)]
    pub capo: u8,
    /// Bars counted before it starts (0: none); not given: the song's own.
    #[serde(default)]
    pub count_in: Option<u8>,
    /// Where to hear it: a link, what a song that isn't in the library yet
    /// is learned from. Empty: none.
    #[serde(default)]
    pub reference: String,
    /// Stems muted or trimmed on this date, each named once: a layer over
    /// the song's own mix, which it never changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stems: Vec<StemMix>,
    /// The patches hardware is put on for this date, in place of the
    /// song's own on the same track and channel, all through the song.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patches: Vec<PatchOverride>,
    /// What timecode sent from here says where the song starts, as each
    /// song of a show has its own hour; not given: the song's own time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timecode: Option<SongTimecode>,
    /// The pad played under its end ([`Transition::Pad`](crate::Transition::Pad)),
    /// or when it's asked for: a sound file, or a folder of them named by
    /// their keys ("C", "Eb pad", "F# minor"), the one in the key it's
    /// played in chosen. Looked for in the song's folder, then in each
    /// folder that's in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pad: Option<RelativePath>,
}

/// Where a song starts on the show's timecode: `01:00:00:00`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub struct SongTimecode {
    pub hours: u8,
    pub minutes: u8,
    pub seconds: u8,
    /// Counted at the rate timecode is sent at.
    pub frames: u8,
}

/// It isn't a timecode: `01:00:00:00`, to `23:59:59:29`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` isn't a timecode: hours, minutes, seconds and frames, like 01:00:00:00")]
pub struct NotATimecode(pub String);

impl core::str::FromStr for SongTimecode {
    type Err = NotATimecode;

    /// Drop-frame's `;` before the frames is a colon too.
    fn from_str(text: &str) -> Result<SongTimecode, NotATimecode> {
        let mut parts = text.trim().split([':', ';']).map(|part| part.trim().parse::<u8>().ok());
        let mut next = |below: u8| parts.next().flatten().filter(|part| *part < below);
        let read = (next(24), next(60), next(60), next(30));
        match (read, parts.next()) {
            ((Some(hours), Some(minutes), Some(seconds), Some(frames)), None) => Ok(SongTimecode {
                hours,
                minutes,
                seconds,
                frames,
            }),
            _ => Err(NotATimecode(text.into())),
        }
    }
}

impl TryFrom<String> for SongTimecode {
    type Error = NotATimecode;

    fn try_from(text: String) -> Result<SongTimecode, NotATimecode> {
        text.parse()
    }
}

impl core::fmt::Display for SongTimecode {
    fn fmt(&self, to: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(to, "{:02}:{:02}:{:02}:{:02}", self.hours, self.minutes, self.seconds, self.frames)
    }
}

impl From<SongTimecode> for String {
    fn from(at: SongTimecode) -> String {
        alloc::format!("{at}")
    }
}

/// A stem on this date: every track of the song named `stem`, a folder of
/// them included, letter case aside.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct StemMix {
    pub stem: String,
    #[serde(default)]
    pub muted: bool,
    /// Tenths of a dB on top of its fader.
    #[serde(default)]
    pub trim_tenths_db: i16,
}

/// The furthest a stem is trimmed, and a pad's level: tenths of a dB.
pub const TRIM_TENTHS_DB: core::ops::RangeInclusive<i16> = -600..=120;

impl StemMix {
    /// Whether it's the stem of a track named `name`.
    #[must_use]
    pub fn is(&self, name: &str) -> bool {
        same_name(&self.stem, name)
    }

    /// Its trim, dB.
    #[must_use]
    pub fn trim_db(&self) -> f64 {
        f64::from(self.trim_tenths_db) / 10.0
    }

    /// Whether it changes nothing.
    #[must_use]
    pub fn is_default(&self) -> bool {
        !self.muted && self.trim_tenths_db == 0
    }
}

/// A synth's patch on this date: every program and bank the song sends from
/// the tracks named `track` on `channel` is this one instead. For a track
/// whose MIDI goes out to a port.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct PatchOverride {
    /// By name, letter case aside: another song's track has another number.
    pub track: String,
    /// The channel it leaves on, 1 to 16; not given: the one the track's
    /// MIDI output is on, or the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
    /// The bank, 0 to 16383: controller 0's value × 128 + controller 32's.
    /// Not given: no bank is sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bank: Option<u16>,
    /// The program, 0 to 127, as it's sent (many synths show one more).
    pub program: u8,
}

impl PatchOverride {
    /// Whether it's a track named `name`'s.
    #[must_use]
    pub fn is(&self, name: &str) -> bool {
        same_name(&self.track, name)
    }

    fn holds(&self) -> bool {
        let channel = self.channel.is_none_or(|channel| (1..=16).contains(&channel));
        !self.track.trim().is_empty() && channel && self.bank.is_none_or(|bank| bank < 16_384) && self.program < 128
    }
}

fn same_name(one: &str, other: &str) -> bool {
    let letters = |name: &str| name.trim().chars().flat_map(char::to_lowercase).collect::<String>();
    letters(one) == letters(other)
}

/// What's heard with the band.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Hears {
    pub click: bool,
    /// The spoken guide: section names, cues.
    pub guide: bool,
    pub tracks: Tracks,
}

impl Default for Hears {
    /// Everything the song's session has.
    fn default() -> Hears {
        Hears {
            click: true,
            guide: true,
            tracks: Tracks::All,
        }
    }
}

impl Hears {
    /// The band alone: no click, no guide, no tracks.
    pub const NOTHING: Hears = Hears {
        click: false,
        guide: false,
        tracks: Tracks::None,
    };
}

/// The backing tracks that play.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "play", rename_all = "snake_case")]
pub enum Tracks {
    None,
    #[default]
    All,
    /// Only these stem groups, by the names of their folders in the song
    /// ("Keys", "BGVs").
    Only {
        groups: Vec<String>,
    },
}

/// A seat's rig for one song.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct SeatRig {
    pub seat: SeatId,
    pub preset: PresetRef,
}

/// A preset, by the library it's in and its path there: the same on every
/// machine with that library, wherever its folder is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct PresetRef {
    pub library: String,
    pub path: RelativePath,
}

/// The lights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShowChoice {
    /// No light show: whatever's up stays.
    None,
    /// The one programmed in the song.
    #[default]
    FromSong,
    /// One generated for it.
    Generated,
    /// Run by hand.
    Busk,
}

/// What's projected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Words {
    None,
    #[default]
    Lyrics,
    /// Its title and who it's by, then its lyrics.
    LyricsAndTitles,
}

impl SongPlan {
    /// Whether it asks for nothing.
    pub fn is_default(&self) -> bool {
        *self == SongPlan::default()
    }

    /// `seat`'s rig, when this date chooses one.
    pub fn rig(&self, seat: &SeatId) -> Option<&PresetRef> {
        self.rigs.iter().find(|rig| &rig.seat == seat).map(|rig| &rig.preset)
    }

    /// `seat` on `preset`; none: what the song has.
    pub(crate) fn set_rig(&mut self, seat: &SeatId, preset: Option<PresetRef>) {
        let at = self.rigs.iter().position(|rig| &rig.seat == seat);
        match (at, preset) {
            (Some(at), Some(preset)) => self.rigs[at].preset = preset,
            (Some(at), None) => {
                self.rigs.remove(at);
            }
            (None, Some(preset)) => self.rigs.push(SeatRig {
                seat: seat.clone(),
                preset,
            }),
            (None, None) => {}
        }
    }

    /// Whether it holds what it may, or the first thing that doesn't.
    pub(crate) fn check(&self) -> Result<(), SetlistError> {
        if !self.album.valid() {
            return Err(SetlistError::InvalidMaster);
        }
        if self.capo > CAPO_MAX {
            return Err(SetlistError::NotACapo { fret: self.capo });
        }
        if let Some(bars) = self.count_in.filter(|bars| *bars > COUNT_IN_MAX) {
            return Err(SetlistError::NotACountIn { bars });
        }
        if let Tracks::Only { groups } = &self.hears.tracks
            && (groups.is_empty() || groups.iter().any(|name| name.trim().is_empty()))
        {
            return Err(SetlistError::NoTracksNamed);
        }
        for (at, mix) in self.stems.iter().enumerate() {
            let again = self.stems[..at].iter().any(|other| other.is(&mix.stem));
            if mix.stem.trim().is_empty() || again || !TRIM_TENTHS_DB.contains(&mix.trim_tenths_db) {
                return Err(SetlistError::NotAStemMix { stem: mix.stem.clone() });
            }
        }
        for (at, patch) in self.patches.iter().enumerate() {
            let again = self.patches[..at]
                .iter()
                .any(|other| other.is(&patch.track) && other.channel == patch.channel);
            if again || !patch.holds() {
                return Err(SetlistError::NotAPatch {
                    track: patch.track.clone(),
                });
            }
        }
        for (at, SeatRig { seat, preset }) in self.rigs.iter().enumerate() {
            if people::seat(seat).is_none() {
                return Err(people::PeopleError::NoSuchSeat { seat: seat.clone() }.into());
            }
            if self.rigs[..at].iter().any(|other| &other.seat == seat) {
                return Err(SetlistError::RigTwice { seat: seat.clone() });
            }
            if !is_id(&preset.library) {
                return Err(SetlistError::NotAnId {
                    id: preset.library.clone(),
                });
            }
        }
        Ok(())
    }
}

/// Whether two titles are one song's: letter case, spaces and punctuation
/// aside.
pub(crate) fn same_title(one: &str, other: &str) -> bool {
    let letters = |title: &str| {
        title
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    match (letters(one), letters(other)) {
        // Nothing but punctuation: only itself.
        (one_letters, other_letters) if one_letters.is_empty() || other_letters.is_empty() => one.trim() == other.trim(),
        (one, other) => one == other,
    }
}

/// The id of an entry for a song called `title` that isn't in the library:
/// `reference:<title>`, numbered past another title's in `entries`. It's
/// no song's: a song's id has no `:` (`SongId::is_valid`), so the library
/// refuses one. Whatever joins the library later, the entry is found by its
/// title or not at all.
pub(crate) fn reference_id(title: &str, library: &Library, entries: &[Entry]) -> SongId {
    let mut base = alloc::format!("reference:{}", song::slug(title).unwrap_or_else(|| "song".into()));
    // Room for its number, whatever the title's length.
    base.truncate(song::ID_MAX - 8);
    let anothers = |id: &SongId| {
        let in_the_set = |entry: &Entry| entry.song() == Some(id) && !same_title(&entry.piece.title(), title);
        library.get(id).is_some() || entries.iter().any(in_the_set)
    };
    let mut id = SongId(base.clone());
    let mut n = 2;
    while anothers(&id) {
        id = SongId(alloc::format!("{base}-{n}"));
        n += 1;
    }
    id
}

// ── what's missing ──────────────────────────────────────────────────────

/// Something a set still needs. Shown as a sentence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "gap", rename_all = "snake_case")]
pub enum Gap {
    /// Nobody holds a position on these songs, of the `of` it's played on
    /// (both none and 0 in a set with no songs yet).
    OpenSeat { position: String, songs: Vec<EntryId>, of: usize },
    /// A song that can't be played from the library as it is.
    SongNotHere { entry: EntryId, title: String, why: NotHere },
    /// Whoever holds a position has nothing to read on these songs, of the
    /// `of` it's played on: the song has no master rhythm chart, and no
    /// part for their seat.
    NoChart { position: String, songs: Vec<EntryId>, of: usize },
}

impl core::fmt::Display for Gap {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Gap::OpenSeat { position, songs, of } if songs.len() == *of => write!(f, "{position}: nobody"),
            Gap::OpenSeat { position, songs, of } => write!(f, "{position}: nobody on {} of {of} songs", songs.len()),
            Gap::SongNotHere { title, why, .. } => match why {
                NotHere::NotInLibrary => write!(f, "{title}: not in the library"),
                NotHere::NoSession => write!(f, "{title}: no session yet"),
                NotHere::Missing { folder } => write!(f, "{title}: {folder} isn't here"),
                NotHere::NoSuchArrangement { name } => {
                    write!(f, "{title}: no arrangement called {name}")
                }
            },
            Gap::NoChart { position, songs, of } => write!(f, "{position}: {} of {of} songs have no chart", songs.len()),
        }
    }
}

/// What `setlist` still needs, from the plan and the library alone (what's
/// on this machine's disk is `SetlistStore::resolve`'s): open seats, songs
/// that aren't here, then charts missing from songs that are. Tech reads
/// no charts.
pub fn gaps(setlist: &Setlist, library: &Library) -> Vec<Gap> {
    let positions = &setlist.details.lineup.positions;
    let ids = |entries: Vec<&Entry>| entries.into_iter().map(|entry| entry.id).collect::<Vec<_>>();
    let open = positions.iter().filter_map(|position| {
        let played: Vec<&Entry> = setlist.songs().filter(|entry| position.plays_on(entry.id)).collect();
        let of = played.len();
        let nobody = |entry: &&Entry| position.holder_on(&setlist.entries, entry.id).is_none();
        let songs = ids(played.into_iter().filter(nobody).collect());
        (position.holders.is_empty() || !songs.is_empty()).then(|| Gap::OpenSeat {
            position: position.name(),
            songs,
            of,
        })
    });
    let missing = setlist.songs().filter_map(|entry| {
        let why = not_here(&entry.piece, library)?;
        Some(Gap::SongNotHere {
            entry: entry.id,
            title: entry.piece.title(),
            why,
        })
    });
    let reads = |seat: &SeatId| people::seat(seat).is_none_or(|seat| seat.family != people::Family::Tech);
    let unread = positions.iter().filter(|position| reads(&position.seat)).filter_map(|position| {
        let played: Vec<&Entry> = setlist.songs().filter(|entry| position.plays_on(entry.id)).collect();
        let of = played.len();
        let nothing_to_read = |entry: &&Entry| {
            let Piece::Song { song, title, .. } = &entry.piece else {
                return false;
            };
            // One that isn't in the library is said above, once.
            let song = library.get_or_titled(song, title).map(|placed| &placed.song);
            song.is_some_and(|song| song.chart.is_none() && !song.parts.iter().any(|part| part.seat == position.seat.0))
        };
        let songs = ids(played.into_iter().filter(nothing_to_read).collect());
        (!songs.is_empty()).then(|| Gap::NoChart {
            position: position.name(),
            songs,
            of,
        })
    });
    open.chain(missing).chain(unread).collect()
}

/// Why a song can't be played, as far as the library knows.
fn not_here(piece: &Piece, library: &Library) -> Option<NotHere> {
    let Piece::Song {
        song, title, arrangement, ..
    } = piece
    else {
        return None;
    };
    let Some(placed) = library.get_or_titled(song, title) else {
        return Some(NotHere::NotInLibrary);
    };
    match placed.session_folder(arrangement.as_deref()) {
        Ok(Some(_)) => None,
        Ok(None) => Some(NotHere::NoSession),
        Err(_) => Some(NotHere::NoSuchArrangement {
            name: arrangement.clone().unwrap_or_default(),
        }),
    }
}

/// A song's own name out of its title in a set: without the folder its mix
/// is in, which a title says where two song files have one name
/// (`Shore · Mix`), as a screen and a finished file name it.
#[must_use]
pub fn song_name(title: &str) -> String {
    let clean = title.replace('_', " ");
    clean
        .strip_suffix(" Mix")
        .map(|name| name.trim_end_matches([' ', '·']))
        .filter(|name| !name.is_empty())
        .unwrap_or(&clean)
        .into()
}

#[cfg(test)]
mod tests;
