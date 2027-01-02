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
use track::{Track, TrackId, Tracks};

use crate::{Format, Loudness, MAX_TAIL_MS, RenderError, SAMPLE_RATES, SILENCE, Sample, clock, safe_name};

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

/// One version of an export: edits tried on a private copy of the song.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BounceVersion {
    /// What it's called: in its files' names (`Song (Ceiling -1).wav`) and
    /// in the report.
    pub name: String,
    /// The edits, in order; none for the song as it is.
    #[serde(default)]
    pub change: Vec<action_call::Call>,
    /// With the song's mastering section or without, whatever the export
    /// says: the plain mix and its masters in one. As the export when not
    /// given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mastering: Option<bool>,
}

/// The most versions one export makes.
pub const MOST_VERSIONS: usize = 16;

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
    /// names in every song. Two of one name: with a folder it is in
    /// (`VOX/Lead`), or its track's number (`#98`). None named: each song's
    /// own ([`buses`]).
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
    /// The mix with each song's mastering section after its master (`true`),
    /// or the mix only. Stems never have it. A song with nothing in its
    /// section isn't made when it's asked for.
    #[serde(default)]
    pub mastering: bool,
    /// Edits tried on a private copy of each song, which is what's
    /// exported: the same list as `listen.compare`'s (mixer and routing
    /// edits; adding, removing, moving, bypassing or setting our own
    /// effects). The song, its history and what plays have nothing of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub change: Vec<action_call::Call>,
    /// Several versions of each song, 16 at most, each with its own files
    /// and figures: `change` first, then the version's own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<BounceVersion>,
    /// Each version's mix once more, turned down to the quietest one's
    /// loudness: to judge by, next to the real files, which stay as they
    /// are (`Song (Loud) at -15.1 LUFS.wav`; `matched` in the report).
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub matched: bool,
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
            mastering: false,
            change: Vec::new(),
            versions: Vec::new(),
            matched: false,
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
        let is_mastered = self.each_version().iter().any(|version| version.mastering == Some(true));
        if is_mastered && !self.mix {
            return Err(RenderError::NothingToMaster);
        }
        if self.matched && (!self.mix || self.versions.len() < 2) {
            return Err(RenderError::NothingToMatch);
        }
        if self.versions.len() > MOST_VERSIONS {
            return Err(RenderError::TooManyVersions {
                count: self.versions.len(),
            });
        }
        for (n, version) in self.versions.iter().enumerate() {
            let same = |other: &BounceVersion| safe_name(other.name.trim()).eq_ignore_ascii_case(&safe_name(version.name.trim()));
            if version.name.trim().is_empty() || self.versions[..n].iter().any(same) {
                return Err(RenderError::VersionName {
                    name: version.name.clone(),
                });
            }
        }
        Ok(())
    }

    /// What is made of each song: one version with no name when none is
    /// asked for, each with all its edits, and whether it's mastered.
    #[must_use]
    pub fn each_version(&self) -> Vec<BounceVersion> {
        if self.versions.is_empty() {
            return alloc::vec![BounceVersion {
                name: String::new(),
                change: self.change.clone(),
                mastering: Some(self.mastering),
            }];
        }
        let whole = |version: &BounceVersion| BounceVersion {
            name: version.name.trim().to_string(),
            change: self.change.iter().chain(&version.change).cloned().collect(),
            mastering: Some(version.mastering.unwrap_or(self.mastering)),
        };
        self.versions.iter().map(whole).collect()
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

/// The stems of one song: [`buses`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Buses {
    /// In track order.
    pub tracks: Vec<TrackId>,
    /// The names no track has.
    pub missing: Vec<String>,
    /// The names several tracks have, each with which one was taken and what
    /// the others are asked for by.
    pub shared: Vec<String>,
}

/// The tracks a song's stems are taken from, in track order: `named` where
/// names are given, else the song's own buses. `heard` says whether a track
/// can be heard at all (it isn't muted, nor in a muted folder).
///
/// A bus is named by its track's name; where several have it, by the
/// folders it is in too (`VOX/Lead`) or by its track's number (`#98`). The
/// first of a name is taken: a bus comes before what's in it.
///
/// The song's own buses: its outermost tracks; where those are one folder
/// holding everything (a mix bus), what's in it instead, and so on down.
#[must_use]
pub fn buses(tracks: &Tracks, named: &[String], heard: impl Fn(TrackId) -> bool) -> Buses {
    if !named.is_empty() {
        let mut buses = Buses::default();
        let mut found = BTreeSet::new();
        for name in named {
            match called(tracks, name).as_slice() {
                [] => buses.missing.push(name.clone()),
                [first, others @ ..] => {
                    found.insert(*first);
                    // What's in the bus is part of it, whatever its name.
                    let others: Vec<String> = others
                        .iter()
                        .filter(|other| !tracks.is_within(**other, *first))
                        .map(|other| format!("#{}", other.0))
                        .collect();
                    if !others.is_empty() {
                        buses
                            .shared
                            .push(format!("{} is #{}, not {}", name.trim(), first.0, others.join(" or ")));
                    }
                }
            }
        }
        buses.tracks = tracks.all().iter().map(|track| track.id).filter(|id| found.contains(id)).collect();
        return buses;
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
    Buses {
        tracks: level,
        ..Buses::default()
    }
}

/// The tracks `name` may mean, in track order: by their whole name, by
/// their number, or by their name and the folders they're in.
fn called(tracks: &Tracks, name: &str) -> Vec<TrackId> {
    let plain = |name: &str| name.trim().to_lowercase();
    let all = |means: &dyn Fn(&Track) -> bool| -> Vec<TrackId> {
        tracks.all().iter().filter(|track| means(track)).map(|track| track.id).collect()
    };
    let by_name = all(&|track| plain(&track.name) == plain(name));
    if !by_name.is_empty() {
        return by_name;
    }
    if let Some(number) = name.trim().strip_prefix('#').and_then(|number| number.parse().ok()) {
        return all(&|track| track.id == TrackId(number));
    }
    all(&|track| {
        let mut at = Some(track);
        name.rsplit('/').all(|asked| {
            let here = at.take();
            at = here.and_then(|track| tracks.get(track.parent?));
            here.is_some_and(|track| plain(&track.name) == plain(asked))
        })
    })
}

/// A song's files' name, without the extension: its title, numbered by its
/// place when there are several (`03 Song`), its version after it when it
/// has a name (`Song (Ceiling -1)`).
#[must_use]
pub fn song_name(title: &str, place: Option<usize>, version: &str) -> String {
    let mut name = title.trim().to_string();
    if let Some(place) = place {
        name = format!("{place:02} {name}");
    }
    if !version.is_empty() {
        name = format!("{name} ({version})");
    }
    safe_name(&name)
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
    /// How long a mix is silent at its end, seconds, when that is
    /// [`LATE_END_S`] or more: the song ends long before its file does.
    /// None for a stem, silent where it doesn't play.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub silent_end_s: Option<f64>,
}

/// What counts as silence at a file's end: -80 dBFS, over a 16-bit file's
/// dither and under what anyone hears of a tail.
pub const SILENT_END: f32 = 1e-4;

/// From how many silent seconds on a file's end is said to come late.
pub const LATE_END_S: f64 = 5.0;

impl BouncedFile {
    /// Its length, seconds.
    #[must_use]
    pub fn length_s(&self) -> f64 {
        self.frames as f64 / f64::from(self.sample_rate.max(1))
    }
}

/// A version's mix turned down to the loudness its song's versions are
/// judged at ([`BounceRequest::matched`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MatchedFile {
    /// Its whole path.
    pub path: String,
    /// What the real file was turned by, dB: 0 for the quietest.
    pub gain_db: f64,
    pub integrated_lufs: f64,
}

/// What each of `loudnesses` is turned by to be as loud as the quietest of
/// them, dB, never up. None for silence, and for all of them when fewer
/// than two can be heard.
#[must_use]
pub fn matched_gains(loudnesses: &[Option<f64>]) -> Vec<Option<f64>> {
    let heard = |lufs: &Option<f64>| lufs.filter(|lufs| *lufs > SILENCE);
    let quietest = loudnesses.iter().filter_map(heard).min_by(f64::total_cmp);
    let are_several = loudnesses.iter().filter_map(heard).count() > 1;
    let gain = |lufs| {
        heard(lufs)
            .zip(quietest)
            .filter(|_| are_several)
            .map(|(lufs, quietest)| quietest - lufs)
    };
    loudnesses.iter().map(gain).collect()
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
    /// Which version of it, when several were asked for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// The mix file has the song's mastering section (`true`), or is the
    /// mix only.
    #[serde(default)]
    pub mastering: bool,
    /// The edits tried on the copy that was exported, which the song hasn't
    /// got: give them to a batch to make them the song's, as one undo step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub change: Vec<action_call::Call>,
    #[serde(flatten)]
    pub phase: BouncePhase,
    /// The step of the song's history that was exported: the last there was
    /// when the song was read, which `restore_history` goes back to. None
    /// until it's read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    /// Whether the files have edits made after that step too: what a window
    /// does is in the song and listed as no step of its own, and a step
    /// still open isn't listed yet.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub edited_since: bool,
    pub files: Vec<BouncedFile>,
    /// Its mix at the loudness of the quietest version, when that was asked
    /// for (`matched`): once all the song's versions are made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched: Option<MatchedFile>,
    /// Buses nothing was heard of, so no file was written.
    #[serde(default)]
    pub silent: Vec<String>,
    /// Buses asked for that the song doesn't have.
    #[serde(default)]
    pub missing: Vec<String>,
    /// Buses asked for by a name several tracks have: which one was made,
    /// and what the others are asked for by.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared: Vec<String>,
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

    fn asked_for(tracks: &Tracks, names: &[&str]) -> Buses {
        let names: Vec<String> = names.iter().map(ToString::to_string).collect();
        buses(tracks, &names, |_| true)
    }

    #[test]
    fn a_songs_buses_are_what_its_one_mix_bus_holds() {
        let found = buses(&album_song(), &[], |id| id != TrackId(1));
        assert_eq!((found.tracks, found.missing), (vec![TrackId(3), TrackId(6)], vec![]));
        // The reference heard too: the outermost tracks are two, and stay.
        assert_eq!(asked_for(&album_song(), &[]).tracks, [TrackId(1), TrackId(2)]);
    }

    #[test]
    fn named_buses_are_found_cased_any_way_in_track_order_and_missing_ones_said() {
        let found = asked_for(&album_song(), &["vox", "Brass", "Drum "]);
        assert_eq!(
            (found.tracks, found.missing),
            (vec![TrackId(3), TrackId(6)], vec!["Brass".to_string()])
        );
        assert!(found.shared.is_empty());
    }

    /// The album song with two tracks called Lead, a third in another
    /// folder, and one with a slash in its name.
    fn two_leads() -> Tracks {
        let more = [
            inside(7, "Lead", 6),
            inside(8, "Lead", 6),
            inside(9, "Synth", 2),
            inside(10, "Lead", 9),
            inside(11, "L/R", 9),
        ];
        Tracks::from_tracks(album_song().all().iter().cloned().chain(more))
    }

    #[test]
    fn a_name_several_tracks_have_takes_the_first_and_says_what_the_others_are_asked_for_by() {
        let found = asked_for(&two_leads(), &["Lead"]);
        assert_eq!(found.tracks, [TrackId(7)]);
        assert_eq!(found.shared, ["Lead is #7, not #8 or #10"]);
    }

    #[test]
    fn a_track_of_a_shared_name_is_asked_for_by_its_folder_or_its_number() {
        for (name, id) in [("synth/lead", 10), ("MIX BUS / Synth/Lead", 10), ("#8", 8), ("l/r", 11)] {
            let found = asked_for(&two_leads(), &[name]);
            assert_eq!(
                (found.tracks, found.missing.len(), found.shared.len()),
                (vec![TrackId(id)], 0, 0),
                "{name}"
            );
        }
        assert_eq!(asked_for(&two_leads(), &["VOX/Lead"]).shared, ["VOX/Lead is #7, not #8"]);
        let none = ["DRUM/Lead", "#99", "#", "/Lead"];
        assert_eq!(asked_for(&two_leads(), &none).missing, none);
    }

    #[test]
    fn a_bus_and_a_track_in_it_of_the_same_name_are_no_question() {
        let tracks = Tracks::from_tracks([Track::new(TrackId(1), "Lead"), inside(2, "Lead", 1)]);
        assert_eq!(
            (asked_for(&tracks, &["Lead"]).tracks, asked_for(&tracks, &["Lead"]).shared.len()),
            (vec![TrackId(1)], 0)
        );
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
    fn copies_at_one_loudness_need_two_versions_of_the_mix() {
        let version = |name: &str| BounceVersion {
            name: name.into(),
            ..BounceVersion::default()
        };
        let mut asked = BounceRequest {
            matched: true,
            versions: vec![version("Mix")],
            ..BounceRequest::default()
        };
        assert_eq!(asked.check(), Err(RenderError::NothingToMatch));
        asked.versions.push(version("Master"));
        assert_eq!(asked.check(), Ok(()));
        (asked.mix, asked.stems) = (false, true);
        assert_eq!(asked.check(), Err(RenderError::NothingToMatch));
    }

    #[test]
    fn versions_are_turned_down_to_the_quietest_heard_and_never_up() {
        let gains = matched_gains(&[Some(-15.0), Some(-12.0), None, Some(SILENCE), Some(-10.5)]);
        assert_eq!(gains, [Some(0.0), Some(-3.0), None, None, Some(-4.5)]);
        assert_eq!(matched_gains(&[Some(-15.0), None]), [None, None], "nothing to judge it against");
    }

    #[test]
    fn songs_are_numbered_in_an_album_and_safe_as_file_names() {
        assert_eq!(song_name(" AC/DC ", Some(3), ""), "03 AC-DC");
        assert_eq!(song_name("Song", None, ""), "Song");
        assert_eq!(song_name("Song", Some(3), "Ceiling -1"), "03 Song (Ceiling -1)");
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
