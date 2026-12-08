//! A song's analysis for agents (`listen.analyze_song`): each track's audio
//! read straight from its items' files (where each plays, its offset, rate,
//! stretch markers and fades; no effects, no faders, no mix rendered), put
//! on the song's beat grid. Per track: energy, hits and brightness; per
//! section (each region): each track's mean and peak energy, the section's
//! energy and how often something hits. Small enough to read in one go;
//! `track` and `section` narrow it.
//!
//! And what `listen.measure_sections` answers ([`SectionsMeasured`]):
//! every section's level from every track, and how much of it is sung from
//! the tracks named as voices, saying which.

use alloc::{string::String, vec::Vec};

use marker::MarkId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::{ListenError, SectionContent};

/// Below this a beat is silence, dBFS.
pub const QUIET_DB: f64 = -80.0;

/// `listen.analyze_song`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AnalyzeSong {
    /// Only tracks whose name holds this (any case), or whose id it is
    /// (`track=3` from the command line is a number: taken as its text).
    #[serde(default, deserialize_with = "name_or_id")]
    #[schemars(with = "Option<String>")]
    pub track: Option<String>,
    /// Only sections (regions) whose name holds this (any case); the curves
    /// span from the first such section's start to the last one's end.
    #[serde(default)]
    pub section: Option<String>,
    /// Curve values per beat: 1 (unless asked) or 2 (half beats).
    #[serde(default)]
    pub per_beat: Option<u8>,
    /// The curves (energy, brightness, hits) as well as the summaries. Given
    /// whenever `track` or `section` is; unless asked otherwise, not for
    /// the whole song, which is long.
    #[serde(default)]
    pub curves: Option<bool>,
    /// Read the files again, though nothing in the song changed.
    #[serde(default)]
    pub fresh: bool,
}

/// A name, or an id given as a number.
fn name_or_id<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Given {
        Name(String),
        Id(u64),
    }
    Ok(Option::<Given>::deserialize(deserializer)?.map(|given| match given {
        Given::Name(name) => name,
        Given::Id(id) => alloc::format!("{id}"),
    }))
}

impl AnalyzeSong {
    /// Values a beat: 1 or 2.
    pub fn per_beat(&self) -> u8 {
        if self.per_beat == Some(2) { 2 } else { 1 }
    }

    /// Whether the answer has curves.
    pub fn curves(&self) -> bool {
        self.curves.unwrap_or(self.track.is_some() || self.section.is_some())
    }

    /// Refused: `per_beat` other than 1 or 2, an empty filter.
    pub fn check(&self) -> Result<(), ListenError> {
        if !matches!(self.per_beat, None | Some(1 | 2)) {
            return Err(ListenError::Failed {
                why: "per_beat is 1 or 2".into(),
            });
        }
        if self.track.as_deref().is_some_and(str::is_empty) || self.section.as_deref().is_some_and(str::is_empty) {
            return Err(ListenError::Failed {
                why: "a filter names something".into(),
            });
        }
        Ok(())
    }

    /// Whether `track` called `name` is asked for.
    pub fn wants_track(&self, track: TrackId, name: &str) -> bool {
        self.track
            .as_deref()
            .is_none_or(|want| holds(name, want) || want.trim().parse::<u64>().is_ok_and(|id| id == track.0))
    }

    /// Whether a section called `name` is asked for.
    pub fn wants_section(&self, name: &str) -> bool {
        self.section.as_deref().is_none_or(|want| holds(name, want))
    }
}

/// Whether `name` holds `want`, in any case.
pub fn holds(name: &str, want: &str) -> bool {
    name.to_lowercase().contains(&want.trim().to_lowercase())
}

/// The song analysed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SongAnalysis {
    /// Beats in the song (beat 0 at 0 s); a curve value is a beat (or half).
    pub beats: u32,
    pub per_beat: u8,
    /// Every track with audio, summed over the whole song.
    pub tracks: Vec<TrackSummary>,
    pub sections: Vec<SectionAnalysis>,
    /// Each track's curves over what was asked, when curves were.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<TrackCurves>,
    /// The seconds each curve value starts at (`from_beat` on), when curves were given.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at_s: Vec<f32>,
    /// What it is: read from the items' files, before effects and faders.
    pub note: String,
    /// How long it took, ms; 0 from the cache.
    pub ms: u32,
    pub cached: bool,
}

/// A track over the whole song.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrackSummary {
    pub track: TrackId,
    pub name: String,
    /// The mean energy of the beats it plays in, dBFS.
    pub mean_db: f32,
    /// Its loudest beat, dBFS.
    pub peak_db: f32,
    pub hits: u32,
    /// Of the song's beats, how many it plays in (0 to 1).
    pub plays: f32,
}

/// One section (region).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SectionAnalysis {
    pub region: MarkId,
    pub name: String,
    pub start: f64,
    pub end: f64,
    pub from_beat: f32,
    pub to_beat: f32,
    /// Every track's energy summed, mean over the section, dBFS.
    pub energy_db: f32,
    /// Hits a beat, every track's together.
    pub hits_per_beat: f32,
    /// Each track that plays in it, loudest first.
    pub tracks: Vec<SectionTrack>,
}

/// A track in a section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SectionTrack {
    pub name: String,
    pub mean_db: f32,
    pub peak_db: f32,
    pub hits: u32,
}

/// A track's curves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrackCurves {
    pub track: TrackId,
    pub name: String,
    /// The beat the first value is.
    pub from_beat: f32,
    /// Energy per beat (or half), dBFS, rounded; -80 is silence.
    pub energy_db: Vec<i16>,
    /// Brightness per beat (or half): its sound's mean frequency, Hz (a
    /// spectral centroid's stand-in); 0 where it's silent.
    pub brightness_hz: Vec<u32>,
    /// Each hit: `[beat, strength 0 to 1]`.
    pub hits: Vec<[f32; 2]>,
}

/// `listen.measure_sections`'s answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SectionsMeasured {
    /// The tracks each section's level is measured from: every track with audio.
    pub measured: Vec<String>,
    /// The tracks counted as sung (by name: vocal, vox, voice, choir,
    /// bgv…); none: nothing is judged vocal.
    pub sung_from: Vec<String>,
    pub note: String,
    pub sections: Vec<SectionContent>,
}

/// Whether a track's name says it's sung.
pub fn sung_name(name: &str) -> bool {
    let name = name.to_lowercase();
    [
        "vocal", "vox", "voc ", "voice", "choir", "bgv", "bv ", "sing", "lead v", "harmony", "harm ",
    ]
    .iter()
    .any(|word| name.contains(word) || name.trim_end() == word.trim_end())
}
