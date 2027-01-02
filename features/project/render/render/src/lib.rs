//! Render: what a render request is, where a whole song starts and ends,
//! the files a request makes, a render's progress and result, and what's
//! measured with it. Values and pure functions; the engine that performs a
//! render is not here.
//!
//! - [`RenderRequest`]: the [`Source`] (the master, a solo of some tracks,
//!   one stem per track), the [`Range`] (the whole song, a span, the time
//!   selection, up to a marker, a region, each region), the [`Format`]
//!   (rate, sample type, channels, file type), the tail, a [`Normalize`]
//!   target, and where the files go ([`Naming`]). Its defaults are the old
//!   `MIX_RENDER`'s (`engine-listen/src/mix_measure.rs:53` at
//!   `6985ad98f`): the master, the whole song, 48 kHz 32-bit float stereo
//!   WAV, `Renders/<song>.wav`.
//! - [`song_end`] and [`song_start`]: **the whole song's length.** The old
//!   engine ended a whole-song render where the last item ends
//!   (`mix_measure.rs:954`), so a song of markers alone rendered nothing.
//!   Here it ends at the latest of the last item's end, the last marker
//!   and the last region's end, unless an `=END` marker says where
//!   (REAPER's project end marker); it starts at 0, or an `=START` marker.
//! - [`plan`]: a request and the song ([`Song`]) → the files to make, each
//!   with its name, its span and what's heard in it ([`PlannedFile`]).
//! - [`RenderState`] and [`RenderState::after`]: a render's progress and
//!   result as state, moved on by [`RenderEvent`]s from the engine.
//! - [`Loudness`]: what's measured with each file (integrated LUFS, true
//!   peak and the rest, values only), and [`normalize_db`]: the gain a
//!   normalise target asks for.
//!
//! - **Listening** ([`ListenAction`], the [`Listening`] service): only what
//!   feeds a point of the mix rendered offline and measured ([`Figures`]),
//!   a drum piece's hits and its mics' alignment, the whole mix measured,
//!   live taps, the listen cache, a track's own samples and peaks.
//!
//! **Naming** follows old Studio (`/`, `\` and `:` become `-`; an empty
//! name is `Mix`; `default_render_file`, `mix_measure.rs:962`) with
//! REAPER's wildcards (`$project`, `$track`, `$tracknumber`, `$region`,
//! `$regionnumber`, `$marker`, `$samplerate`, `$format`, `$index`), since
//! old Studio's one pattern was `$project`.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    collections::BTreeSet,
    format,
    string::{String, ToString},
    vec::Vec,
};

use marker::{MarkId, Marks};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::{TrackId, Tracks};

/// What's heard in a render.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum Source {
    /// The whole mix, at the master.
    #[default]
    Master,
    /// The master with these tracks soloed, as the solo buttons would (a
    /// folder brings what's inside it): one file. The old `MIX_RENDER`'s
    /// `tracks`, and "selected tracks" when the selection is given.
    Solo { tracks: BTreeSet<TrackId> },
    /// One file per track, each soloed so: stems. Each has been through its
    /// folders, buses and the master, so together they are the mix.
    Stems { tracks: BTreeSet<TrackId> },
    /// One file per track as it leaves its own fader, before its folder: the
    /// track alone, at the level its fader gives it.
    Alone { tracks: BTreeSet<TrackId> },
    /// One file per version of the song: the whole mix with that version's
    /// tracks heard and every other version's silent (a vocal per language,
    /// each language a file). Nothing is soloed, and the song keeps the
    /// mutes it has: only the copy rendered is changed.
    Versions { versions: Vec<Version> },
}

/// One version of a song: what it's called, and the tracks only it has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Version {
    /// Its file's `$track`.
    pub name: String,
    /// Tracks, folders or VCAs.
    pub tracks: BTreeSet<TrackId>,
}

/// The versions `chosen` tracks stand for, in track order: tracks of one
/// name (cased any way) are one version, so a lead and a choir that each
/// have an `English` make one English mix.
#[must_use]
pub fn versions(tracks: &Tracks, chosen: &[TrackId]) -> Vec<Version> {
    let mut out: Vec<Version> = Vec::new();
    for track in tracks.all().iter().filter(|track| chosen.contains(&track.id)) {
        let name = track.name.trim();
        match out.iter_mut().find(|version| version.name.to_lowercase() == name.to_lowercase()) {
            Some(version) => {
                version.tracks.insert(track.id);
            }
            None => out.push(Version {
                name: name.to_string(),
                tracks: [track.id].into(),
            }),
        }
    }
    out
}

/// The effects an export would go without as things are, each in the words
/// its own report uses, by what's exported: a solo counts in the plain mix
/// only, and a stem has its own tracks' alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LeftOut {
    /// [`Source::Master`], with what's soloed now.
    pub mix: Vec<String>,
    /// The mix with nothing soloed, as a bounce renders it.
    pub whole_mix: Vec<String>,
    /// [`Source::Stems`] of the tracks asked for.
    pub stems: Vec<String>,
    /// [`Source::Alone`] of them.
    pub alone: Vec<String>,
}

/// Which part of the song.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "range", rename_all = "snake_case")]
pub enum Range {
    /// From the song's start to its end ([`song_start`], [`song_end`]).
    #[default]
    WholeSong,
    /// From `from` to `to`, seconds.
    Span { from: f64, to: f64 },
    /// The time selection.
    TimeSelection,
    /// From the song's start up to a marker (or a region's end).
    ToMarker { marker: MarkId },
    /// One region.
    Region { region: MarkId },
    /// One file per region, in time order.
    EachRegion,
}

/// A sample rate a file can have.
pub const SAMPLE_RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

/// How each sample is written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Sample {
    Int16,
    Int24,
    Int32,
    #[default]
    Float32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Channels {
    Mono,
    #[default]
    Stereo,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FileType {
    #[default]
    Wav,
    Aiff,
    Flac,
}

impl FileType {
    pub fn extension(self) -> &'static str {
        match self {
            FileType::Wav => "wav",
            FileType::Aiff => "aif",
            FileType::Flac => "flac",
        }
    }
}

/// What a file is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Format {
    #[serde(default = "rate")]
    pub sample_rate: u32,
    #[serde(default)]
    pub sample: Sample,
    #[serde(default)]
    pub channels: Channels,
    #[serde(default)]
    pub file_type: FileType,
}

fn rate() -> u32 {
    48_000
}

impl Default for Format {
    /// 48 kHz, 32-bit float, stereo WAV: the old `MIX_RENDER`'s.
    fn default() -> Format {
        Format {
            sample_rate: rate(),
            sample: Sample::Float32,
            channels: Channels::Stereo,
            file_type: FileType::Wav,
        }
    }
}

/// What level a file is brought to, after it's measured.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "normalize", rename_all = "snake_case")]
pub enum Normalize {
    /// As it is.
    #[default]
    Off,
    /// Its sample peak to `dbfs`.
    Peak { dbfs: f64 },
    /// Its integrated loudness to `lufs`, held under `ceiling` dBTP true
    /// peak if one is given.
    Loudness {
        lufs: f64,
        #[serde(default)]
        ceiling: Option<f64>,
    },
}

/// Where the files go and what they're called.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Naming {
    /// Counted from the song's folder (`Renders`), or a whole path
    /// (`/home/me/Desktop`, `D:\Mixes`): any folder one can write to. A file
    /// already there is kept and the new one is `Name (2)`.
    #[serde(default = "renders")]
    pub folder: String,
    /// The name, wildcards and all (see the crate's page).
    #[serde(default = "project")]
    pub pattern: String,
}

fn renders() -> String {
    "Renders".to_string()
}

fn project() -> String {
    "$project".to_string()
}

impl Default for Naming {
    fn default() -> Naming {
        Naming {
            folder: renders(),
            pattern: project(),
        }
    }
}

/// The longest tail a render takes past its range, ms.
pub const MAX_TAIL_MS: u32 = 60_000;

/// How long a tail must stay under its level to end there, ms.
pub const TAIL_QUIET_MS: u32 = 100;

/// One render asked for.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RenderRequest {
    /// Triangular dither before quantizing integer samples.
    #[serde(default)]
    pub dither: bool,
    #[serde(default)]
    pub source: Source,
    #[serde(default)]
    pub range: Range,
    #[serde(default)]
    pub format: Format,
    /// How long past the range's end it goes on (reverb tails), ms: the
    /// most, with `tail_until_db`.
    #[serde(default)]
    pub tail_ms: u32,
    /// The tail stops once everything stays under this level (dBFS) for
    /// [`TAIL_QUIET_MS`]; none: the whole `tail_ms`.
    #[serde(default)]
    pub tail_until_db: Option<f64>,
    #[serde(default)]
    pub normalize: Normalize,
    #[serde(default)]
    pub naming: Naming,
    /// With the song's mastering section after the master (`true`), or the
    /// mix only. For the mix and its versions; a stem has none.
    #[serde(default)]
    pub mastering: bool,
}

/// The song a render is planned against: what [`plan`] reads.
#[derive(Debug, Clone, Copy)]
pub struct Song<'a> {
    /// The song's name (its file's), for `$project`.
    pub title: &'a str,
    pub tracks: &'a Tracks,
    pub marks: &'a Marks,
    /// Where the last item heard in the mix ends, seconds (0 with none).
    pub items_end: f64,
    /// The tracks that aren't heard in the mix and play on past its end (a
    /// click for the headphones), with where each ends: a file of one that's
    /// asked for is as long as it is.
    pub longer: &'a [(TrackId, f64)],
    /// The time selection, if there is one.
    pub selection: Option<(f64, f64)>,
}

/// REAPER's project start and end markers.
pub const START_MARKER: &str = "=START";
pub const END_MARKER: &str = "=END";

/// The explicit end, shared by playback and export.
pub fn end_marker(marks: &Marks) -> Option<f64> {
    marks
        .markers()
        .iter()
        .find(|marker| marker.name == END_MARKER)
        .map(|marker| marker.at)
}

/// Where a whole song starts: an `=START` marker, else 0.
pub fn song_start(marks: &Marks) -> f64 {
    marks
        .markers()
        .iter()
        .find(|marker| marker.name == START_MARKER)
        .map_or(0.0, |marker| marker.at)
}

/// Where a whole song ends, seconds: an `=END` marker; else the latest of
/// where the last item ends (`items_end`), the last marker and the last
/// region's end. 0 for a song with none of them.
pub fn song_end(items_end: f64, marks: &Marks) -> f64 {
    if let Some(end) = end_marker(marks) {
        return end;
    }
    let markers = marks
        .markers()
        .iter()
        .filter(|marker| marker.name != START_MARKER)
        .map(|marker| marker.at);
    let regions = marks.regions().iter().map(|region| region.end);
    markers.chain(regions).fold(items_end.max(0.0), f64::max)
}

/// What's heard in one file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "hears", rename_all = "snake_case")]
pub enum Hears {
    Master,
    /// The master with these soloed.
    Solo {
        tracks: BTreeSet<TrackId>,
    },
    /// The master, nothing soloed, with `heard` unmuted and `silent` muted.
    Version {
        heard: BTreeSet<TrackId>,
        silent: BTreeSet<TrackId>,
    },
    /// One point of the mix, alone (a listen's; never planned).
    Point {
        point: Point,
    },
}

/// One file a render makes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlannedFile {
    /// `folder/name.extension`, counted from the song's folder unless the
    /// folder asked for is a whole path ([`is_whole`]).
    pub path: String,
    /// Seconds: the range's start…
    pub from: f64,
    /// …and its end, the tail added.
    pub to: f64,
    pub hears: Hears,
}

impl PlannedFile {
    /// How many frames it holds at `rate`: its length, rounded to the
    /// nearest (as the old engine's `song_frames`).
    pub fn frames(&self, rate: u32) -> u64 {
        ((self.to - self.from).max(0.0) * f64::from(rate) + 0.5) as u64
    }
}

/// A file name made safe: old Studio's rule (`/`, `\`, `:` → `-`; empty
/// → `Mix`), and the other characters no file system takes.
pub fn safe_name(name: &str) -> String {
    let name: String = name
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .collect();
    if name.is_empty() { "Mix".to_string() } else { name }
}

/// Whether `path` is a whole one, on any system (`/mixes`, `D:\mixes`,
/// `\\server\mixes`), rather than one counted from the song's folder.
#[must_use]
pub fn is_whole(path: &str) -> bool {
    let on_a_drive = matches!(path.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic());
    path.starts_with('/') || path.starts_with("\\\\") || on_a_drive
}

/// What the wildcards stand for in one file.
struct Words<'a> {
    project: &'a str,
    track: Option<(&'a str, usize)>,
    region: Option<(&'a str, u32)>,
    marker: &'a str,
    format: Format,
    index: usize,
}

/// `pattern` with its wildcards filled in; one it doesn't know stays as
/// written. Longest names first, so `$tracknumber` isn't `$track` + "number".
fn fill(pattern: &str, words: &Words) -> String {
    let rate = format!("{}", words.format.sample_rate);
    let track = words.track.map(|(name, _)| name.to_string()).unwrap_or_default();
    let number = words.track.map(|(_, n)| format!("{:02}", n + 1)).unwrap_or_default();
    let region = words.region.map(|(name, _)| name.to_string()).unwrap_or_default();
    let region_number = words.region.map(|(_, n)| format!("{n}")).unwrap_or_default();
    let index = format!("{:03}", words.index + 1);
    let table: [(&str, &str); 9] = [
        ("$regionnumber", &region_number),
        ("$tracknumber", &number),
        ("$samplerate", &rate),
        ("$project", words.project),
        ("$region", &region),
        ("$marker", words.marker),
        ("$format", words.format.file_type.extension()),
        ("$track", &track),
        ("$index", &index),
    ];
    let mut out = String::new();
    let mut rest = pattern;
    'scan: while !rest.is_empty() {
        for (word, value) in &table {
            if let Some(after) = rest.strip_prefix(word) {
                out.push_str(value);
                rest = after;
                continue 'scan;
            }
        }
        let c = rest.chars().next().expect("not empty");
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// The files `request` makes of `song`, in order: one per region for
/// [`Range::EachRegion`], times one per track for
/// [`Source::Stems`] and [`Source::Alone`], or per version; each
/// with its span (the tail added) and what's heard. Two that would get
/// the same name (on a disk that has one name for `Kick` and `kick` too)
/// get `-2`, `-3`… Refused when it can't be made.
pub fn plan(request: &RenderRequest, song: Song) -> Result<Vec<PlannedFile>, RenderError> {
    check(request)?;
    let start = song_start(song.marks);
    let end = song_end(song.items_end, song.marks);
    // (from, to, the region it's of)
    type Span<'a> = (f64, f64, Option<(&'a str, u32)>);
    let spans: Vec<Span<'_>> = match request.range {
        Range::WholeSong => [(start, end, None)].to_vec(),
        Range::Span { from, to } => [(from, to, None)].to_vec(),
        Range::TimeSelection => {
            let (from, to) = song.selection.ok_or(RenderError::NoTimeSelection)?;
            [(from, to, None)].to_vec()
        }
        Range::ToMarker { marker } => {
            let to = song
                .marks
                .marker(marker)
                .map(|marker| marker.at)
                .or_else(|| song.marks.region(marker).map(|region| region.end))
                .ok_or(RenderError::NoSuchMark { mark: marker })?;
            [(start, to, None)].to_vec()
        }
        Range::Region { region } => {
            let found = song.marks.region(region).ok_or(RenderError::NoSuchMark { mark: region })?;
            [(found.start, found.end, Some((found.name.as_str(), found.number.unwrap_or(0))))].to_vec()
        }
        Range::EachRegion => {
            if song.marks.regions().is_empty() {
                return Err(RenderError::NoRegions);
            }
            song.marks
                .regions()
                .iter()
                .enumerate()
                .map(|(n, region)| {
                    (
                        region.start,
                        region.end,
                        Some((region.name.as_str(), region.number.unwrap_or(n as u32 + 1))),
                    )
                })
                .collect()
        }
    };
    for (from, to, _) in &spans {
        if !(from.is_finite() && to.is_finite() && to > from) {
            return Err(RenderError::EmptyRange { from: *from, to: *to });
        }
    }
    // (what's heard, the track it's a stem of)
    let hears: Vec<(Hears, Option<TrackId>)> = match &request.source {
        Source::Master => [(Hears::Master, None)].to_vec(),
        Source::Versions { versions } => {
            if versions.is_empty() || versions.iter().any(|version| version.tracks.is_empty()) {
                return Err(RenderError::NoTracks);
            }
            let mut every: BTreeSet<TrackId> = BTreeSet::new();
            for track in versions.iter().flat_map(|version| &version.tracks) {
                if song.tracks.get(*track).is_none() {
                    return Err(RenderError::NoSuchTrack { track: *track });
                }
                every.insert(*track);
            }
            let of = |version: &Version| Hears::Version {
                heard: version.tracks.clone(),
                silent: every.difference(&version.tracks).copied().collect(),
            };
            versions.iter().map(|version| (of(version), None)).collect()
        }
        Source::Solo { tracks } | Source::Stems { tracks } | Source::Alone { tracks } => {
            if tracks.is_empty() {
                return Err(RenderError::NoTracks);
            }
            if let Some(track) = tracks.iter().find(|track| song.tracks.get(**track).is_none()) {
                return Err(RenderError::NoSuchTrack { track: *track });
            }
            // In track order, as a list shows them.
            let each = |hears: fn(TrackId) -> Hears| {
                let asked = song.tracks.all().iter().map(|track| track.id).filter(|id| tracks.contains(id));
                asked.map(|id| (hears(id), Some(id))).collect()
            };
            match &request.source {
                Source::Alone { .. } => each(|track| Hears::Point {
                    point: Point::post_fader(track),
                }),
                Source::Stems { .. } => each(|track| Hears::Solo { tracks: [track].into() }),
                Source::Master | Source::Versions { .. } | Source::Solo { .. } => [(Hears::Solo { tracks: tracks.clone() }, None)].to_vec(),
            }
        }
    };
    let tail = f64::from(request.tail_ms) / 1000.0;
    let mut out: Vec<PlannedFile> = Vec::new();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    for (from, to, region) in &spans {
        let marker = song
            .marks
            .markers()
            .iter()
            .rfind(|marker| marker.at <= *from)
            .map_or("", |marker| marker.name.as_str());
        for (n, (hear, stem)) in hears.iter().enumerate() {
            let asked = |track: &TrackId| match &request.source {
                Source::Master => false,
                Source::Solo { tracks } => tracks.contains(track),
                Source::Versions { versions } => versions[n].tracks.contains(track),
                Source::Stems { .. } | Source::Alone { .. } => *stem == Some(*track),
            };
            let to = if request.range == Range::WholeSong {
                let longer = song.longer.iter().filter(|(track, _)| asked(track)).map(|(_, end)| *end);
                song_end(longer.fold(song.items_end, f64::max), song.marks)
            } else {
                *to
            };
            let track = match &request.source {
                Source::Versions { versions } => Some((versions[n].name.as_str(), n)),
                _ => stem.and_then(|id| Some((song.tracks.get(id)?.name.as_str(), song.tracks.index_of(id)?))),
            };
            let words = Words {
                project: song.title,
                track,
                region: *region,
                marker,
                format: request.format,
                index: out.len(),
            };
            let name = safe_name(&fill(&request.naming.pattern, &words));
            let extension = request.format.file_type.extension();
            let folder = request.naming.folder.trim_end_matches('/');
            let place = |name: &str| {
                // The root (`/`) is a folder too.
                if request.naming.folder.is_empty() {
                    format!("{name}.{extension}")
                } else {
                    format!("{folder}/{name}.{extension}")
                }
            };
            let mut path = place(&name);
            let mut n = 2;
            while taken.contains(&path.to_lowercase()) {
                path = place(&format!("{name}-{n}"));
                n += 1;
            }
            taken.insert(path.to_lowercase());
            out.push(PlannedFile {
                path,
                from: *from,
                to: to + tail,
                hears: hear.clone(),
            });
        }
    }
    Ok(out)
}

/// Whether a request can be made at all, the song aside.
pub fn check(request: &RenderRequest) -> Result<(), RenderError> {
    let format = request.format;
    if !SAMPLE_RATES.contains(&format.sample_rate) {
        return Err(RenderError::SampleRate { rate: format.sample_rate });
    }
    if format.file_type == FileType::Flac && matches!(format.sample, Sample::Float32 | Sample::Int32) {
        return Err(RenderError::FormatSample { format });
    }
    if request.tail_ms > MAX_TAIL_MS {
        return Err(RenderError::TailTooLong { ms: request.tail_ms });
    }
    if let Some(db) = request.tail_until_db
        && !(-144.0..=0.0).contains(&db)
    {
        return Err(RenderError::TailLevel { db });
    }
    if request.mastering && !matches!(request.source, Source::Master | Source::Versions { .. }) {
        return Err(RenderError::NothingToMaster);
    }
    match request.normalize {
        Normalize::Off => {}
        Normalize::Peak { dbfs } if (-60.0..=0.0).contains(&dbfs) => {}
        Normalize::Loudness { lufs, ceiling }
            if (-60.0..=0.0).contains(&lufs) && ceiling.is_none_or(|ceiling| (-20.0..=0.0).contains(&ceiling)) => {}
        Normalize::Peak { .. } | Normalize::Loudness { .. } => {
            return Err(RenderError::Target {
                normalize: request.normalize,
            });
        }
    }
    if request.naming.pattern.trim().is_empty() {
        return Err(RenderError::EmptyName);
    }
    let folder = &request.naming.folder;
    if !is_whole(folder) && folder.split(['/', '\\']).any(|part| part == "..") {
        return Err(RenderError::FolderOutside);
    }
    Ok(())
}

/// What's measured of a rendered file (the old `MIX_RENDER`'s `lufs` and
/// `peak`, `MIX_MEASURE`'s figures): values only, measured by the engine.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Loudness {
    /// Integrated loudness, LUFS (EBU R128, gated).
    pub integrated_lufs: f64,
    /// The loudest 3 s, LUFS.
    pub short_term_max_lufs: f64,
    /// Loudness range, LU.
    pub range_lu: f64,
    /// True peak, dBTP.
    pub true_peak_dbtp: f64,
    /// Sample peak, dBFS.
    pub peak_dbfs: f64,
}

/// What a silent file measures: the old meter's floor.
pub const SILENCE: f64 = -200.0;

/// The gain `normalize` asks of a file measured `loudness`, dB: to its
/// target, held so its true peak stays under a loudness target's
/// ceiling. Silence isn't raised.
pub fn normalize_db(normalize: Normalize, loudness: &Loudness) -> f64 {
    match normalize {
        Normalize::Off => 0.0,
        Normalize::Peak { .. } if loudness.peak_dbfs <= SILENCE => 0.0,
        Normalize::Peak { dbfs } => dbfs - loudness.peak_dbfs,
        Normalize::Loudness { .. } if loudness.integrated_lufs <= SILENCE => 0.0,
        Normalize::Loudness { lufs, ceiling } => {
            let gain = lufs - loudness.integrated_lufs;
            match ceiling {
                Some(ceiling) => gain.min(ceiling - loudness.true_peak_dbtp),
                None => gain,
            }
        }
    }
}

/// One file made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RenderedFile {
    /// Offline effects that passed dry, including track and song position.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub losses: Vec<String>,
    pub path: String,
    pub frames: u64,
    pub loudness: Loudness,
    /// The normalising gain put on it, dB.
    #[serde(default)]
    pub gain_db: f64,
}

/// Why a render stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "failure", rename_all = "snake_case")]
pub enum Failure {
    /// Someone stopped it.
    Cancelled,
    /// A file couldn't be written.
    Write { path: String, why: String },
    /// The engine couldn't render (a plug-in, the graph).
    Engine { why: String },
}

/// A render's progress and result. A Room kind of state (everyone with
/// the song open sees it), never saved.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RenderState {
    #[default]
    Idle,
    Rendering {
        files: Vec<PlannedFile>,
        /// Those finished, in order.
        done: Vec<RenderedFile>,
        /// How far into the current file, 0 to 1.
        progress: f64,
    },
    Finished {
        files: Vec<RenderedFile>,
    },
    Stopped {
        failure: Failure,
        /// Those finished before it stopped.
        done: Vec<RenderedFile>,
    },
}

/// What the engine says as it renders.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum RenderEvent {
    Started { files: Vec<PlannedFile> },
    Progress { progress: f64 },
    FileDone { file: RenderedFile },
    Failed { failure: Failure },
}

impl RenderState {
    /// The state after `event`, or why it can't follow this one: a render
    /// starts only when none is running, a file finishes in its turn, and
    /// the last one done finishes the render.
    pub fn after(&self, event: &RenderEvent) -> Result<RenderState, RenderError> {
        match (self, event) {
            (RenderState::Rendering { .. }, RenderEvent::Started { .. }) => Err(RenderError::Busy),
            (_, RenderEvent::Started { files }) if files.is_empty() => Err(RenderError::NothingToRender),
            (_, RenderEvent::Started { files }) => Ok(RenderState::Rendering {
                files: files.clone(),
                done: Vec::new(),
                progress: 0.0,
            }),
            (RenderState::Rendering { files, done, .. }, RenderEvent::Progress { progress }) => Ok(RenderState::Rendering {
                files: files.clone(),
                done: done.clone(),
                progress: if progress.is_nan() { 0.0 } else { progress.clamp(0.0, 1.0) },
            }),
            (RenderState::Rendering { files, done, .. }, RenderEvent::FileDone { file }) => {
                let expected = &files[done.len()];
                if expected.path != file.path {
                    return Err(RenderError::OutOfTurn { path: file.path.clone() });
                }
                let mut done = done.clone();
                done.push(file.clone());
                Ok(if done.len() == files.len() {
                    RenderState::Finished { files: done }
                } else {
                    RenderState::Rendering {
                        files: files.clone(),
                        done,
                        progress: 0.0,
                    }
                })
            }
            (RenderState::Rendering { done, .. }, RenderEvent::Failed { failure }) => Ok(RenderState::Stopped {
                failure: failure.clone(),
                done: done.clone(),
            }),
            (
                RenderState::Idle | RenderState::Finished { .. } | RenderState::Stopped { .. },
                RenderEvent::Progress { .. } | RenderEvent::FileDone { .. } | RenderEvent::Failed { .. },
            ) => Err(RenderError::NotRendering),
        }
    }

    /// How far the whole render is, 0 to 1: files done and the current one's part.
    pub fn fraction(&self) -> f64 {
        match self {
            RenderState::Idle | RenderState::Stopped { .. } => 0.0,
            RenderState::Finished { .. } => 1.0,
            RenderState::Rendering { files, done, progress } => (done.len() as f64 + progress) / files.len().max(1) as f64,
        }
    }
}

/// Why a render can't be planned, or an event can't follow.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum RenderError {
    #[error("{rate} Hz isn't a rate a file can have")]
    SampleRate { rate: u32 },
    #[error("that file type can't hold that kind of sample")]
    FormatSample { format: Format },
    #[error("a tail of {ms} ms is longer than a minute")]
    TailTooLong { ms: u32 },
    #[error("a tail ends under a level from -144 to 0 dBFS, not {db}")]
    TailLevel { db: f64 },
    #[error("that normalising target is out of range")]
    Target { normalize: Normalize },
    #[error("a render needs a name")]
    EmptyName,
    #[error("a folder counted from the song's can't go above it: give its whole path")]
    FolderOutside,
    #[error("{path} is a sound file the song plays: give the render another name or folder")]
    OverMedia { path: String },
    #[error("there's no time selection")]
    NoTimeSelection,
    #[error("there's no marker or region {}", mark.0)]
    NoSuchMark { mark: MarkId },
    #[error("the song has no regions")]
    NoRegions,
    #[error("{from} to {to} is nothing to render")]
    EmptyRange { from: f64, to: f64 },
    #[error("no tracks to render")]
    NoTracks,
    #[error("there's no track {}", track.0)]
    NoSuchTrack { track: TrackId },
    #[error("a render is already running")]
    Busy,
    #[error("no render is running")]
    NotRendering,
    #[error("nothing to render")]
    NothingToRender,
    #[error("an export makes at most {} versions, not {count}", MOST_VERSIONS)]
    TooManyVersions { count: usize },
    #[error("each version needs a name of its own, not {name:?}")]
    VersionName { name: String },
    #[error("mastering goes on the mix: ask for the mix (or its versions), or leave mastering out")]
    NothingToMaster,
    #[error("copies at one loudness (`matched`) are of the mix in its versions: ask for the mix and two versions or more")]
    NothingToMatch,
    #[error("{path} finished out of its turn")]
    OutOfTurn { path: String },
}

/// The JSON Schema of [`RenderRequest`], for the command line's and MCP's lists.
pub fn request_schema() -> schemars::Schema {
    schemars::schema_for!(RenderRequest)
}

mod listening;
pub use self::listening::*;

mod analysis;
pub use self::analysis::*;

mod trace;
pub use self::trace::*;

mod sound;
pub use self::sound::*;

mod mixdown;
pub use self::mixdown::*;

mod report;
pub use self::report::*;

mod bounce;
pub use self::bounce::*;

#[cfg(test)]
mod tests;
