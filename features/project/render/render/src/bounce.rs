//! Bouncing: a song's mix and its stems, or every song of a set, made into
//! files in one go ([`BounceRequest`]), with each file's loudness and true
//! peak ([`BounceReport`]).
//!
//! What differs from a render ([`crate::RenderRequest`]): one pass of a song
//! makes its mix and all its stems; a stem is a bus as it goes into the mix,
//! before the master's own effects, so the stems add up to what the master
//! is given (a track sent straight to the master aside from them); every
//! file of a song starts at the song's start and is exactly as long as the
//! others; and a file already there is never written over.

use alloc::{
    collections::BTreeSet,
    format,
    string::{String, ToString},
    vec::Vec,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::{TrackId, Tracks};

use crate::{Format, Loudness, MAX_TAIL_MS, RenderError, SAMPLE_RATES, Sample, clock, safe_name};

/// Which bounce, by its number (from 1, per engine).
pub type BounceId = u64;

/// The songs a bounce makes files of.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BounceSongs {
    /// The song that's open.
    #[default]
    Open,
    /// Every song of the setlist being played that's on this machine, in
    /// its order: the album.
    PlayingSet,
    /// The same, of this setlist (its id or name).
    Setlist(String),
    /// These, in this order: each a title, an entry's id or a session folder.
    Named(Vec<String>),
}

fn yes() -> bool {
    true
}

fn int24() -> Sample {
    Sample::Int24
}

fn tail() -> u32 {
    10_000
}

#[expect(clippy::unnecessary_wraps, reason = "serde's default for an optional field")]
fn quiet() -> Option<f64> {
    Some(-90.0)
}

/// What to bounce. Its defaults: the open song's mix, 24-bit WAV at the
/// rate it plays at, until it has rung out (10 s at most).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BounceRequest {
    #[serde(default)]
    pub songs: BounceSongs,
    /// The whole mix, at the master.
    #[serde(default = "yes")]
    pub mix: bool,
    /// A file per bus.
    #[serde(default)]
    pub stems: bool,
    /// The buses that are stems, by track name (cased any way): the same
    /// names in every song. None named: each song's own ([`buses`]).
    #[serde(default)]
    pub buses: Vec<String>,
    #[serde(default = "int24")]
    pub sample: Sample,
    /// None: the rate the project plays at.
    #[serde(default)]
    pub sample_rate: Option<u32>,
    /// How long past the song's end it goes on, ms: the most, with
    /// `tail_until_db`.
    #[serde(default = "tail")]
    pub tail_ms: u32,
    /// The tail ends once the mix and every stem stay under this, dBFS.
    /// `null`: the whole `tail_ms`.
    #[serde(default = "quiet")]
    pub tail_until_db: Option<f64>,
    /// The folder the files go in, a whole path. None: `Renders` beside the
    /// song, or beside the songs' folders for several.
    #[serde(default)]
    pub folder: Option<String>,
}

impl Default for BounceRequest {
    fn default() -> BounceRequest {
        BounceRequest {
            songs: BounceSongs::Open,
            mix: true,
            stems: false,
            buses: Vec::new(),
            sample: int24(),
            sample_rate: None,
            tail_ms: tail(),
            tail_until_db: quiet(),
            folder: None,
        }
    }
}

impl BounceRequest {
    /// Whether it can be made at all, the songs aside.
    ///
    /// # Errors
    ///
    /// Neither a mix nor stems, no songs named, a rate no file has, or a
    /// tail out of range.
    pub fn check(&self) -> Result<(), RenderError> {
        if !self.mix && !self.stems {
            return Err(RenderError::NothingToRender);
        }
        if matches!(&self.songs, BounceSongs::Named(names) if names.is_empty()) {
            return Err(RenderError::NothingToRender);
        }
        if let Some(rate) = self.sample_rate
            && !SAMPLE_RATES.contains(&rate)
        {
            return Err(RenderError::SampleRate { rate });
        }
        if self.tail_ms > MAX_TAIL_MS {
            return Err(RenderError::TailTooLong { ms: self.tail_ms });
        }
        if let Some(db) = self.tail_until_db
            && !(-144.0..=0.0).contains(&db)
        {
            return Err(RenderError::TailLevel { db });
        }
        Ok(())
    }

    /// The files' format, for a project playing at `rate`.
    #[must_use]
    pub fn format(&self, rate: u32) -> Format {
        Format {
            sample_rate: self.sample_rate.unwrap_or(rate),
            sample: self.sample,
            ..Format::default()
        }
    }
}

/// The tracks a song's stems are taken from, in track order: `named` where
/// names are given, else the song's own buses. `heard` says whether a track
/// can be heard at all (it isn't muted, nor in a muted folder).
///
/// The song's own buses: its outermost tracks; where those are one folder
/// holding everything (a mix bus), what's in it instead, and so on down.
///
/// With them, the names no track has.
#[must_use]
pub fn buses(tracks: &Tracks, named: &[String], heard: impl Fn(TrackId) -> bool) -> (Vec<TrackId>, Vec<String>) {
    let plain = |name: &str| name.trim().to_lowercase();
    if !named.is_empty() {
        let mut missing = Vec::new();
        let mut found = BTreeSet::new();
        for name in named {
            // The first of that name: a bus comes before what's in it.
            match tracks.all().iter().find(|track| plain(&track.name) == plain(name)) {
                Some(track) => {
                    found.insert(track.id);
                }
                None => missing.push(name.clone()),
            }
        }
        let in_order = tracks.all().iter().map(|track| track.id).filter(|id| found.contains(id)).collect();
        return (in_order, missing);
    }
    let inside = |folder: Option<TrackId>| -> Vec<TrackId> {
        tracks
            .all()
            .iter()
            .filter(|track| track.parent == folder && heard(track.id))
            .map(|track| track.id)
            .collect()
    };
    let mut level = inside(None);
    // At most as deep as there are tracks, whatever a merge left.
    for _ in 0..tracks.all().len() {
        let [only] = level.as_slice() else { break };
        let within = inside(Some(*only));
        if within.is_empty() {
            break;
        }
        level = within;
    }
    (level, Vec::new())
}

/// A song's files' name, without the extension: its title, numbered by its
/// place when there are several (`03 Song`).
#[must_use]
pub fn song_name(title: &str, place: Option<usize>) -> String {
    match place {
        Some(place) => safe_name(&format!("{place:02} {}", title.trim())),
        None => safe_name(title.trim()),
    }
}

/// What one bounced file holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "holds", rename_all = "snake_case")]
pub enum Holds {
    Mix,
    /// One bus, by its track's name.
    Stem {
        bus: String,
    },
}

/// One file written, and what it measures.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BouncedFile {
    /// Offline effects that passed dry, including track and song position.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub losses: Vec<String>,
    /// Its whole path.
    pub path: String,
    #[serde(flatten)]
    pub holds: Holds,
    pub frames: u64,
    pub sample_rate: u32,
    pub loudness: Loudness,
    /// Samples over full scale: cut there in a 24-bit file, kept in a float.
    pub clips: u64,
}

impl BouncedFile {
    /// Its length, seconds.
    #[must_use]
    pub fn length_s(&self) -> f64 {
        self.frames as f64 / f64::from(self.sample_rate.max(1))
    }
}

/// Where a song of a bounce, or the whole of it, is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum BouncePhase {
    #[default]
    Waiting,
    Running,
    Finished,
    Failed {
        why: String,
    },
    /// Stopped when asked: the song under way has no files.
    Cancelled,
}

/// One song of a bounce.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BouncedSong {
    pub title: String,
    #[serde(flatten)]
    pub phase: BouncePhase,
    pub files: Vec<BouncedFile>,
    /// Buses nothing was heard of, so no file was written.
    #[serde(default)]
    pub silent: Vec<String>,
    /// Buses asked for that the song doesn't have.
    #[serde(default)]
    pub missing: Vec<String>,
}

/// A bounce as it goes and after.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BounceReport {
    pub id: BounceId,
    /// Its job, which `jobs.cancel_job` stops.
    #[serde(default)]
    pub job: Option<u64>,
    /// The folder the files go in.
    pub folder: String,
    #[serde(flatten)]
    pub phase: BouncePhase,
    pub songs: Vec<BouncedSong>,
    /// How far through, 0 to 1.
    pub progress: f64,
    pub elapsed_s: f64,
    /// Seconds of song rendered.
    pub rendered_s: f64,
}

impl BounceReport {
    /// Whether it is still going.
    #[must_use]
    pub fn running(&self) -> bool {
        matches!(self.phase, BouncePhase::Waiting | BouncePhase::Running)
    }

    /// The phase its songs' come to: failed when one did, by its name.
    #[must_use]
    pub fn outcome(&self) -> BouncePhase {
        if self.songs.iter().any(|song| song.phase == BouncePhase::Cancelled) {
            return BouncePhase::Cancelled;
        }
        let failed: Vec<&str> = self
            .songs
            .iter()
            .filter(|song| matches!(song.phase, BouncePhase::Failed { .. }))
            .map(|song| song.title.as_str())
            .collect();
        if failed.is_empty() {
            BouncePhase::Finished
        } else {
            BouncePhase::Failed {
                why: format!("not made: {}", failed.join(", ")),
            }
        }
    }

    /// The status line: `Song 2 of 10, 14%`, `Finished in 4:10 (12.0x
    /// realtime)`, `Failed: why`, `Cancelled after 0:12`.
    #[must_use]
    pub fn status(&self) -> String {
        let taken = clock(self.elapsed_s);
        match &self.phase {
            BouncePhase::Waiting | BouncePhase::Running => {
                let at = self.songs.iter().position(|song| song.phase == BouncePhase::Running).unwrap_or(0);
                let percent = (self.progress.clamp(0.0, 1.0) * 100.0) as u32;
                format!("Song {} of {}, {percent}%", at + 1, self.songs.len())
            }
            BouncePhase::Finished if self.elapsed_s > 0.0 => {
                let tenths = (self.rendered_s / self.elapsed_s * 10.0 + 0.5) as u64;
                format!("Finished in {taken} ({}.{}x realtime)", tenths / 10, tenths % 10)
            }
            BouncePhase::Finished => "Finished".to_string(),
            BouncePhase::Failed { why } => format!("Failed: {why}"),
            BouncePhase::Cancelled => format!("Cancelled after {taken}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use track::Track;

    use super::*;

    fn inside(id: u64, name: &str, parent: u64) -> Track {
        Track {
            parent: Some(TrackId(parent)),
            ..Track::new(TrackId(id), name)
        }
    }

    /// A muted reference; a mix bus holding drums (kick, snare) and vocals.
    fn album_song() -> Tracks {
        Tracks::from_tracks([
            Track::new(TrackId(1), "REF"),
            Track::new(TrackId(2), "MIX BUS"),
            inside(3, "DRUM", 2),
            inside(4, "Kick", 3),
            inside(5, "Snare", 3),
            inside(6, "VOX", 2),
        ])
    }

    #[test]
    fn a_songs_buses_are_what_its_one_mix_bus_holds() {
        let (found, missing) = buses(&album_song(), &[], |id| id != TrackId(1));
        assert_eq!((found, missing), (vec![TrackId(3), TrackId(6)], vec![]));
        // The reference heard too: the outermost tracks are two, and stay.
        assert_eq!(buses(&album_song(), &[], |_| true).0, [TrackId(1), TrackId(2)]);
    }

    #[test]
    fn named_buses_are_found_cased_any_way_in_track_order_and_missing_ones_said() {
        let named = ["vox".to_string(), "Brass".to_string(), "Drum ".to_string()];
        let (found, missing) = buses(&album_song(), &named, |_| true);
        assert_eq!((found, missing), (vec![TrackId(3), TrackId(6)], vec!["Brass".to_string()]));
    }

    #[test]
    fn asked_with_nothing_it_is_the_open_songs_mix_in_24_bit_at_its_own_rate() {
        let asked: BounceRequest = serde_json::from_str("{}").unwrap();
        assert_eq!(asked, BounceRequest::default());
        assert_eq!(
            (asked.format(44_100).sample_rate, asked.format(44_100).sample),
            (44_100, Sample::Int24)
        );
        let album: BounceRequest =
            serde_json::from_str(r#"{"songs": {"setlist": "Album"}, "stems": true, "tail_until_db": null}"#).unwrap();
        assert_eq!(
            (album.songs, album.stems, album.tail_until_db),
            (BounceSongs::Setlist("Album".into()), true, None)
        );
    }

    #[test]
    fn it_is_refused_with_nothing_to_make_or_a_rate_or_tail_out_of_range() {
        let with = |change: fn(&mut BounceRequest)| {
            let mut asked = BounceRequest::default();
            change(&mut asked);
            asked.check()
        };
        assert_eq!(with(|_| ()), Ok(()));
        assert_eq!(with(|asked| asked.mix = false), Err(RenderError::NothingToRender));
        assert_eq!(
            with(|asked| asked.songs = BounceSongs::Named(vec![])),
            Err(RenderError::NothingToRender)
        );
        assert_eq!(
            with(|asked| asked.sample_rate = Some(11_025)),
            Err(RenderError::SampleRate { rate: 11_025 })
        );
        assert_eq!(with(|asked| asked.tail_ms = 60_001), Err(RenderError::TailTooLong { ms: 60_001 }));
        assert_eq!(
            with(|asked| asked.tail_until_db = Some(3.0)),
            Err(RenderError::TailLevel { db: 3.0 })
        );
    }

    #[test]
    fn songs_are_numbered_in_an_album_and_safe_as_file_names() {
        assert_eq!(song_name(" AC/DC ", Some(3)), "03 AC-DC");
        assert_eq!(song_name("Song", None), "Song");
    }

    #[test]
    fn it_says_where_it_is_and_which_songs_failed() {
        let song = |title: &str, phase| BouncedSong {
            title: title.into(),
            phase,
            ..BouncedSong::default()
        };
        let mut report = BounceReport {
            phase: BouncePhase::Running,
            songs: vec![song("A", BouncePhase::Finished), song("B", BouncePhase::Running)],
            progress: 0.5,
            ..BounceReport::default()
        };
        assert_eq!(report.status(), "Song 2 of 2, 50%");
        report.songs[1].phase = BouncePhase::Failed { why: "no media".into() };
        report.phase = report.outcome();
        assert_eq!(report.status(), "Failed: not made: B");
    }
}
