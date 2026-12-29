//! A song, and the library: every song under one folder.
//!
//! - [`Song`]: what a song is, apart from its recording: its id (written in
//!   its file, the same on every machine), title, artist, writers, CCLI
//!   number, default key, tempo, length, tags, energy, colour, notes, its
//!   session folder and its other arrangements' (each a path relative to
//!   the song's own folder), and its chart (a file, relative the same way).
//! - [`PartChart`]: a chart for one part (bass, sax, keys…) beside the
//!   master rhythm chart, in its instrument's transposition ([`Written`]),
//!   given as well as the master chart or instead of it.
//! - [`RelativePath`]: a path inside a folder, never out of it, never
//!   absolute: what lets a library be moved, copied to another disk or
//!   opened on another machine and still load.
//! - [`Library`]: every song, each with the folder it is in (relative to
//!   the songs' root). [`LibraryAction`] and [`Library::apply`]: putting a
//!   song in, taking one out, and when each is refused.
//!
//! A song is **not** project document state: it is not in a session's
//! history. Its recording, sections, chart text and key changes are the
//! session's; this is what a list of songs shows and what a setlist
//! points at.
//!
//! Old Studio, at `6985ad98f`: the library's face
//! (`apps/studio/src/songs.rs` `Entry`: id, title, artist, key, tempo,
//! tags, energy, ready), the player's song (`apps/studio/src/song.rs`:
//! length), `features/library/src/model.rs` `Song` (writers, CCLI, colour,
//! arrangements each with a session) and `setfile.rs` (a song is named by
//! its id and found wherever its folder is). There the library was a Drive
//! document; here it is the song files under a folder.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use song_key::Key;

/// The longest id, in bytes.
pub const ID_MAX: usize = 64;

/// The most energy a song can have (old Studio's library rated 1 to 5; 0
/// is not rated).
pub const ENERGY_MAX: u8 = 5;

/// A song's colour from its title, `0xrrggbb`, when nobody has set one:
/// the same title is always the same colour, on every machine, so a song
/// is recognised by its colour before its name is read. Old Studio's
/// `title_color` (`engine-runtime/src/client/setlist.rs:42` at
/// `6985ad98f`): the hue from the title's FNV-1a hash (trimmed, lower
/// case), saturation 0.62 and lightness 0.52, where a tab's white title
/// stays legible.
pub fn title_colour(title: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in title.trim().to_lowercase().bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    let (saturation, lightness) = (0.62, 0.52);
    let positive = |v: f64| if v < 0.0 { -v } else { v };
    let chroma = (1.0 - positive(2.0 * lightness - 1.0)) * saturation;
    let h = f64::from(hash % 360) / 60.0;
    let x = chroma * (1.0 - positive(h % 2.0 - 1.0));
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a sixth of the circle, 0 to 5")]
    let (r, g, b) = match h as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = lightness - chroma / 2.0;
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a channel in 0..=255, rounded")]
    let byte = |v: f64| ((v + m).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    byte(r) << 16 | byte(g) << 8 | byte(b)
}

/// A song's id: written in its file, the same wherever the file is.
/// Letters, digits, `-` and `_`, at most [`ID_MAX`] of them (a UUID, as
/// old Studio's session headers had, or a slug of the title).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct SongId(pub String);

impl SongId {
    /// Whether this can be a song's id.
    pub fn is_valid(&self) -> bool {
        is_id(&self.0)
    }

    /// The id a title makes: lower-case letters and digits, every run of
    /// anything else one `-` (old `slugify`, the library's convention).
    /// None when the title has no letter or digit.
    pub fn from_title(title: &str) -> Option<SongId> {
        slug(title).map(SongId)
    }
}

impl core::fmt::Display for SongId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Whether `text` can be an id: letters, digits, `-` and `_`, 1 to
/// [`ID_MAX`] of them. Setlists' and series' ids follow the same rule.
pub fn is_id(text: &str) -> bool {
    !text.is_empty() && text.len() <= ID_MAX && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Lower-case ASCII letters and digits of `text`, every run of anything
/// else one `-`, none at either end, at most [`ID_MAX`] long.
pub fn slug(text: &str) -> Option<String> {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(ID_MAX);
    while out.ends_with('-') {
        out.pop();
    }
    (!out.is_empty()).then_some(out)
}

/// A path inside a folder: `/`-separated names, none of them empty, `.`
/// or `..`, never starting with `/` or a drive letter, no `\`. `.` alone
/// is the folder itself.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
pub struct RelativePath(String);

impl RelativePath {
    /// The folder itself.
    pub fn here() -> RelativePath {
        RelativePath(".".into())
    }

    /// `text` as a path inside a folder, or why it isn't one. A trailing
    /// `/` is dropped.
    pub fn new(text: &str) -> Result<RelativePath, PathError> {
        let text = text.trim_end_matches('/');
        if text == "." {
            return Ok(RelativePath::here());
        }
        let refused = |why| PathError { path: text.into(), why };
        if text.is_empty() {
            return Err(refused(PathProblem::Empty));
        }
        if text.starts_with('/') || text.as_bytes().get(1) == Some(&b':') {
            return Err(refused(PathProblem::Absolute));
        }
        if text.contains('\\') {
            return Err(refused(PathProblem::Backslash));
        }
        if text.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
            return Err(refused(PathProblem::OutOfTheFolder));
        }
        Ok(RelativePath(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this is the folder itself.
    pub fn is_here(&self) -> bool {
        self.0 == "."
    }

    /// Each name along the path (none for the folder itself).
    pub fn parts(&self) -> impl Iterator<Item = &str> {
        self.0.split('/').filter(|part| *part != ".")
    }

    /// `other` inside this.
    pub fn join(&self, other: &RelativePath) -> RelativePath {
        match (self.is_here(), other.is_here()) {
            (true, _) => other.clone(),
            (false, true) => self.clone(),
            (false, false) => RelativePath(alloc::format!("{}/{}", self.0, other.0)),
        }
    }
}

impl TryFrom<String> for RelativePath {
    type Error = PathError;

    fn try_from(text: String) -> Result<RelativePath, PathError> {
        RelativePath::new(&text)
    }
}

impl From<RelativePath> for String {
    fn from(path: RelativePath) -> String {
        path.0
    }
}

impl core::fmt::Display for RelativePath {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a path can't be one inside a folder.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[error("`{path}` isn't a path inside the folder: {why}")]
pub struct PathError {
    pub path: String,
    pub why: PathProblem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PathProblem {
    #[error("it's empty")]
    Empty,
    #[error("it starts at the top of a disk, so it would break when the folder moves")]
    Absolute,
    #[error("it has a `\\`: write folders with `/`")]
    Backslash,
    #[error("it leaves the folder (`..`, `.` or an empty name)")]
    OutOfTheFolder,
}

/// Another way to play a song (old `library`'s arrangement, old
/// `setfile`'s `@Live`): its own session folder, relative to the song's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Arrangement {
    pub name: String,
    pub session: RelativePath,
}

/// A song: what lists show and setlists point at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Song {
    pub id: SongId,
    pub title: String,
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default)]
    pub writers: Vec<String>,
    #[serde(default)]
    pub ccli: Option<String>,
    /// Its session folder, relative to the song's own folder (`.`: the
    /// song's folder is the session's). None: no session yet (old
    /// setlists' `= Title` lines).
    #[serde(default)]
    pub session: Option<RelativePath>,
    /// Its other versions, each a session of its own, by name.
    #[serde(default)]
    pub arrangements: Vec<Arrangement>,
    /// The key it's played in unless a setlist says otherwise.
    #[serde(default)]
    pub key: Option<Key>,
    /// Beats per minute.
    #[serde(default)]
    pub tempo: Option<f64>,
    /// How long it runs, in seconds, when known.
    #[serde(default)]
    pub length: Option<f64>,
    /// What it is to whoever sorts sessions: `live`, `studio`, `christmas`,
    /// a church… (lowercase, each once). A set it's in adds its own on
    /// the Sessions page (a show: live; studio work: studio).
    #[serde(default)]
    pub tags: Vec<String>,
    /// How far along it is, as studio work.
    #[serde(default)]
    pub stage: Option<Stage>,
    /// 1 to [`ENERGY_MAX`]; 0 is not rated.
    #[serde(default)]
    pub energy: u8,
    /// `0xrrggbb`, so it's recognised before it's read.
    #[serde(default)]
    pub colour: Option<u32>,
    #[serde(default)]
    pub notes: String,
    /// Its chart (a `.kf` file), relative to the song's folder: the
    /// master rhythm chart, the one every musician gets.
    #[serde(default)]
    pub chart: Option<RelativePath>,
    /// Charts for one part (a seat of the lineup's vocabulary), beside the
    /// master rhythm chart (`chart`).
    #[serde(default)]
    pub parts: Vec<PartChart>,
}

/// A chart for one part of a song: who it's for, where it is, how the
/// instrument reads, and whether it replaces the master rhythm chart.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct PartChart {
    /// A seat id of the lineup's vocabulary (`people::DEFAULT`): `bass`,
    /// `sax`, `trumpet`, `keys`.
    pub seat: String,
    /// The part's `.kf`, relative to the song's folder.
    pub chart: RelativePath,
    /// The instrument's transposition: what key the part is written in.
    #[serde(default)]
    pub written: Written,
    /// True: whoever plays the seat gets this instead of the master rhythm
    /// chart; false: as well as it.
    #[serde(default)]
    pub instead: bool,
}

/// How an instrument's part is written against concert pitch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Written {
    /// As it sounds: piano, guitar, bass, trombone, flute.
    #[default]
    Concert,
    /// A B♭ instrument: trumpet, clarinet, tenor and soprano sax.
    Bb,
    /// An E♭ instrument: alto and baritone sax.
    Eb,
    /// An F instrument: horn.
    F,
}

impl Written {
    /// Every transposition, in order.
    pub const ALL: [Written; 4] = [Written::Concert, Written::Bb, Written::Eb, Written::F];

    /// How far above concert pitch the part is written, in semitones,
    /// within an octave: a B♭ instrument reads a major second up (2), an
    /// E♭ one a major sixth (9), an F one a fifth (7).
    pub fn semitones(self) -> i8 {
        match self {
            Written::Concert => 0,
            Written::Bb => 2,
            Written::Eb => 9,
            Written::F => 7,
        }
    }

    /// Its name in files (`eb`).
    pub fn name(self) -> &'static str {
        match self {
            Written::Concert => "concert",
            Written::Bb => "bb",
            Written::Eb => "eb",
            Written::F => "f",
        }
    }

    /// The transposition named `name`, any case.
    pub fn named(name: &str) -> Option<Written> {
        Written::ALL
            .into_iter()
            .find(|written| written.name().eq_ignore_ascii_case(name.trim()))
    }
}

/// Where a studio session is, writing to release (the prototype's ribbon).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Writing,
    Recording,
    Editing,
    Mixing,
    Mastering,
    Approval,
    Complete,
    Released,
    Archived,
}

impl Stage {
    /// Every stage, in order.
    pub const ALL: [Stage; 9] = [
        Stage::Writing,
        Stage::Recording,
        Stage::Editing,
        Stage::Mixing,
        Stage::Mastering,
        Stage::Approval,
        Stage::Complete,
        Stage::Released,
        Stage::Archived,
    ];

    /// Its name in files and actions (`mixing`).
    pub fn name(self) -> &'static str {
        match self {
            Stage::Writing => "writing",
            Stage::Recording => "recording",
            Stage::Editing => "editing",
            Stage::Mixing => "mixing",
            Stage::Mastering => "mastering",
            Stage::Approval => "approval",
            Stage::Complete => "complete",
            Stage::Released => "released",
            Stage::Archived => "archived",
        }
    }

    /// The stage named `name`, any case.
    pub fn named(name: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|stage| stage.name().eq_ignore_ascii_case(name.trim()))
    }

    /// Its name as a screen shows it (`Mixing`).
    pub fn label(self) -> &'static str {
        match self {
            Stage::Writing => "Writing",
            Stage::Recording => "Recording",
            Stage::Editing => "Editing",
            Stage::Mixing => "Mixing",
            Stage::Mastering => "Mastering",
            Stage::Approval => "Approval",
            Stage::Complete => "Complete",
            Stage::Released => "Released",
            Stage::Archived => "Archived",
        }
    }
}

/// A tag as kept: trimmed, lowercase; none when empty.
pub fn tag(text: &str) -> Option<String> {
    let tag = text.trim().to_lowercase();
    (!tag.is_empty()).then_some(tag)
}

impl Song {
    /// A song with only a title, its id the title's slug, its session the
    /// song's folder.
    pub fn titled(title: &str) -> Song {
        Song {
            id: SongId::from_title(title).unwrap_or(SongId(String::new())),
            title: title.into(),
            artist: None,
            writers: Vec::new(),
            ccli: None,
            session: Some(RelativePath::here()),
            arrangements: Vec::new(),
            key: None,
            tempo: None,
            length: None,
            tags: Vec::new(),
            stage: None,
            energy: 0,
            colour: None,
            notes: String::new(),
            chart: None,
            parts: Vec::new(),
        }
    }

    /// The session folder an arrangement plays from (the song's own when
    /// `arrangement` is None), relative to the song's folder.
    pub fn session_of(&self, arrangement: Option<&str>) -> Result<Option<&RelativePath>, SongError> {
        match arrangement {
            None => Ok(self.session.as_ref()),
            Some(name) => self
                .arrangements
                .iter()
                .find(|a| a.name == name)
                .map(|a| Some(&a.session))
                .ok_or_else(|| SongError::NoSuchArrangement {
                    song: self.id.clone(),
                    name: name.into(),
                }),
        }
    }

    /// Whether every field holds what it may, or the first that doesn't.
    pub fn check(&self) -> Result<(), SongError> {
        if !self.id.is_valid() {
            return Err(SongError::NotAnId { id: self.id.0.clone() });
        }
        if self.title.trim().is_empty() {
            return Err(SongError::NoTitle);
        }
        if let Some(bpm) = self.tempo
            && !(bpm.is_finite() && bpm > 0.0 && bpm <= 999.0)
        {
            return Err(SongError::NotATempo { bpm });
        }
        if let Some(seconds) = self.length
            && !(seconds.is_finite() && seconds >= 0.0)
        {
            return Err(SongError::NotALength { seconds });
        }
        if self.energy > ENERGY_MAX {
            return Err(SongError::NotAnEnergy { energy: self.energy });
        }
        if let Some(key) = self.key
            && key.root > 11
        {
            return Err(SongError::NoSuchRoot { root: key.root });
        }
        if let Some(colour) = self.colour
            && colour > 0xff_ffff
        {
            return Err(SongError::NotAColour { colour });
        }
        let mut names: Vec<&str> = self.arrangements.iter().map(|a| a.name.as_str()).collect();
        if names.iter().any(|name| name.trim().is_empty()) {
            return Err(SongError::UnnamedArrangement);
        }
        names.sort_unstable();
        if let Some(pair) = names.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(SongError::RepeatedArrangement { name: pair[0].into() });
        }
        self.check_parts()
    }

    /// Whether each part chart names a seat, once per chart file.
    fn check_parts(&self) -> Result<(), SongError> {
        if let Some(part) = self.parts.iter().find(|part| !is_id(&part.seat)) {
            return Err(SongError::NotASeat { seat: part.seat.clone() });
        }
        let repeated = self.parts.iter().enumerate().find(|(at, part)| {
            self.parts[..*at]
                .iter()
                .any(|other| other.seat == part.seat && other.chart == part.chart)
        });
        match repeated {
            Some((_, part)) => Err(SongError::RepeatedPart {
                seat: part.seat.clone(),
                chart: part.chart.clone(),
            }),
            None => Ok(()),
        }
    }
}

/// A song in the library, and the folder it's in, relative to the songs'
/// root.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Placed {
    pub folder: RelativePath,
    pub song: Song,
}

impl Placed {
    /// Its session folder (or an arrangement's), relative to the songs'
    /// root. None: no session yet.
    pub fn session_folder(&self, arrangement: Option<&str>) -> Result<Option<RelativePath>, SongError> {
        Ok(self.song.session_of(arrangement)?.map(|session| self.folder.join(session)))
    }
}

/// Every song under the songs' root, by id.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Library {
    songs: BTreeMap<SongId, Placed>,
}

/// What a person does to the library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum LibraryAction {
    /// Put `song` in the library, or change every field of the one with
    /// its id (old `STUDIO_LIBRARY_SONG_PUT`). A new song goes in `folder`
    /// (its title, as a folder name, when not given); a song already in
    /// stays where it is unless `folder` names another.
    PutSong {
        song: Song,
        #[serde(default)]
        folder: Option<RelativePath>,
    },
    /// Take song `id` out of the library. Its folder and session stay on
    /// disk; only its song file goes.
    RemoveSong { id: SongId },
    /// Who song `id` is by, as its rows say it ("Nights Out · 2:03");
    /// none, or only spaces, for nobody named.
    SetArtist {
        id: SongId,
        #[serde(default)]
        artist: Option<String>,
    },
    /// Song `id`'s tags, all of them (each kept lowercase, once).
    /// `set_song_tags`: a bare `set_tags` is the lighting patch's (a
    /// fixture's tags).
    #[serde(rename = "set_song_tags")]
    SetTags {
        id: SongId,
        #[serde(default)]
        tags: Vec<String>,
    },
    /// How far along song `id` is as studio work; none for not studio work.
    #[serde(rename = "set_song_stage")]
    SetStage {
        id: SongId,
        #[serde(default)]
        stage: Option<Stage>,
    },
}

/// Why a song or a library action was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum SongError {
    #[error("`{id}` can't be an id: letters, digits, `-` and `_`, at most 64")]
    NotAnId { id: String },
    #[error("a song needs a title")]
    NoTitle,
    #[error("{bpm} isn't a tempo (above 0, at most 999 BPM)")]
    NotATempo { bpm: f64 },
    #[error("{seconds} isn't a length in seconds")]
    NotALength { seconds: f64 },
    #[error("energy is 1 to 5 (0 for not rated), not {energy}")]
    NotAnEnergy { energy: u8 },
    #[error("there's no root {root}: a root is 0 (C) to 11 (B)")]
    NoSuchRoot { root: u8 },
    #[error("{colour:#x} isn't a colour (0xrrggbb)")]
    NotAColour { colour: u32 },
    #[error("an arrangement needs a name")]
    UnnamedArrangement,
    #[error("two arrangements are called `{name}`")]
    RepeatedArrangement { name: String },
    #[error("`{seat}` can't be a seat: letters, digits, `-` and `_` (bass, sax, keys)")]
    NotASeat { seat: String },
    #[error("seat `{seat}` has chart `{chart}` twice")]
    RepeatedPart { seat: String, chart: RelativePath },
    #[error("song `{song}` has no arrangement called `{name}`")]
    NoSuchArrangement { song: SongId, name: String },
    #[error("there's no song `{id}` in the library")]
    NoSuchSong { id: SongId },
    #[error("`{folder}` already holds song `{song}`")]
    FolderTaken { folder: RelativePath, song: SongId },
    #[error("a song's title must make a folder name: give it a folder")]
    NoFolder,
    #[error(transparent)]
    Path(#[from] PathError),
}

impl Library {
    /// A library of these songs, each where it is. The first of two with
    /// one id is kept (the caller reports the other).
    pub fn from_songs(songs: impl IntoIterator<Item = Placed>) -> Library {
        let mut out = BTreeMap::new();
        for placed in songs {
            out.entry(placed.song.id.clone()).or_insert(placed);
        }
        Library { songs: out }
    }

    pub fn get(&self, id: &SongId) -> Option<&Placed> {
        self.songs.get(id)
    }

    /// The song called `title`, in any case: how a setlist that names a
    /// song by an id the library doesn't know finds it.
    pub fn by_title(&self, title: &str) -> Option<&Placed> {
        let title = title.trim();
        (!title.is_empty())
            .then(|| {
                self.songs
                    .values()
                    .find(|placed| placed.song.title.trim().eq_ignore_ascii_case(title))
            })
            .flatten()
    }

    /// `id`'s song, else the one called `title`.
    pub fn get_or_titled(&self, id: &SongId, title: &str) -> Option<&Placed> {
        self.get(id).or_else(|| self.by_title(title))
    }

    /// Every song, by id.
    pub fn songs(&self) -> impl Iterator<Item = &Placed> {
        self.songs.values()
    }

    pub fn len(&self) -> usize {
        self.songs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.songs.is_empty()
    }

    /// The song whose folder is `folder`, if any.
    pub fn in_folder(&self, folder: &RelativePath) -> Option<&Placed> {
        self.songs.values().find(|placed| &placed.folder == folder)
    }

    /// The song titled `title` (old `STUDIO_SET_SONG_ADD` adds by title),
    /// ignoring case.
    pub fn titled(&self, title: &str) -> Option<&Placed> {
        let title = title.trim();
        self.songs
            .values()
            .find(|placed| placed.song.title.trim().eq_ignore_ascii_case(title))
    }

    /// Songs whose title or artist has `query` in it, ignoring ASCII case
    /// (old `STUDIO_LIBRARY`'s `query`).
    pub fn search<'a>(&'a self, query: &'a str) -> impl Iterator<Item = &'a Placed> + 'a {
        let has = move |text: &str| text.to_ascii_lowercase().contains(&query.to_ascii_lowercase());
        self.songs
            .values()
            .filter(move |placed| has(&placed.song.title) || placed.song.artist.as_deref().is_some_and(has))
    }

    /// The library after `action`, or why it's refused: a song that isn't
    /// one ([`Song::check`]), a folder another song has, a new song whose
    /// title makes no folder name, removing a song that isn't there.
    pub fn apply(&self, action: &LibraryAction) -> Result<Library, SongError> {
        let mut next = self.clone();
        match action {
            LibraryAction::PutSong { song, folder } => {
                song.check()?;
                let folder = match (folder, self.songs.get(&song.id)) {
                    (Some(folder), _) => folder.clone(),
                    (None, Some(placed)) => placed.folder.clone(),
                    (None, None) => folder_for(&song.title).ok_or(SongError::NoFolder)?,
                };
                if let Some(other) = self.in_folder(&folder)
                    && other.song.id != song.id
                {
                    return Err(SongError::FolderTaken {
                        folder,
                        song: other.song.id.clone(),
                    });
                }
                next.songs.insert(
                    song.id.clone(),
                    Placed {
                        folder,
                        song: song.clone(),
                    },
                );
            }
            LibraryAction::RemoveSong { id } => {
                next.songs.remove(id).ok_or_else(|| SongError::NoSuchSong { id: id.clone() })?;
            }
            LibraryAction::SetArtist { id, artist } => {
                let placed = next.songs.get_mut(id).ok_or_else(|| SongError::NoSuchSong { id: id.clone() })?;
                placed.song.artist = artist.as_deref().map(str::trim).filter(|artist| !artist.is_empty()).map(Into::into);
            }
            LibraryAction::SetTags { id, tags } => {
                let placed = next.songs.get_mut(id).ok_or_else(|| SongError::NoSuchSong { id: id.clone() })?;
                let mut kept: Vec<String> = Vec::new();
                for one in tags.iter().filter_map(|t| tag(t)) {
                    if !kept.contains(&one) {
                        kept.push(one);
                    }
                }
                placed.song.tags = kept;
            }
            LibraryAction::SetStage { id, stage } => {
                let placed = next.songs.get_mut(id).ok_or_else(|| SongError::NoSuchSong { id: id.clone() })?;
                placed.song.stage = *stage;
            }
        }
        Ok(next)
    }
}

/// The folder a new song titled `title` goes in: its title, with what a
/// file system can't hold (`/ \ : * ? " < > |`, control characters)
/// left out, and no leading or trailing dot or space.
pub fn folder_for(title: &str) -> Option<RelativePath> {
    let name: String = title
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !c.is_control())
        .collect();
    let name = name.trim_matches(|c: char| c == '.' || c.is_whitespace());
    RelativePath::new(name).ok()
}

/// The song's own file among `texts`, a session folder's `.session` files
/// without their ending: the one named for the `folder`, else for the folder
/// `above` it (`<song>/Mix/<song>.session`, where each of a song's sessions
/// has a folder of its own), else the only one. With none, or several of
/// other names, the folder's name: what its file will be called.
///
/// The one rule for it: what opens, saves and names a song all ask here.
pub fn session_name<'a>(above: Option<&str>, folder: &'a str, texts: &'a [impl AsRef<str>]) -> &'a str {
    let named = |name: &str| texts.iter().map(AsRef::as_ref).find(|text| text.trim() == name.trim());
    let only = || match texts {
        [only] => Some(only.as_ref()),
        _ => None,
    };
    named(folder).or_else(|| named(above?)).or_else(only).unwrap_or(folder)
}

/// What a person calls the song in a session folder: its file's name
/// ([`session_name`]). A folder that got a file of its own name beside the
/// song's (`<song>/Mix/Mix.session`) is still the song's.
pub fn session_title<'a>(above: Option<&'a str>, folder: &'a str, texts: &'a [impl AsRef<str>]) -> &'a str {
    above
        .map(str::trim)
        .filter(|above| texts.iter().any(|text| text.as_ref().trim() == *above))
        .unwrap_or_else(|| session_name(above, folder, texts).trim())
}

/// The JSON Schema of [`LibraryAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(LibraryAction)
}

#[cfg(test)]
mod tests;
