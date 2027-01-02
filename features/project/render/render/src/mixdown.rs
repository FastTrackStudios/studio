//! **What a render or a listen plays the song through**: a mix of its own
//! ([`Mixdown::start`]), made fresh for each file or point from the song as
//! it is, apart from playback, so a render never changes what is heard.
//! The engine provides it (its graph, built for a copy of the song); a test
//! provides one of its own.

use alloc::{boxed::Box, string::String, vec::Vec};

use marker::Marks;
use track::{TrackId, Tracks};

use crate::{Hears, Song};

/// The song a render is planned against, owned: what [`Song`] borrows,
/// where the files go, and a key that changes whenever anything heard
/// could change (what a listen kept is keyed on it).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SongNow {
    pub title: String,
    /// The folder the song's files are in; renders go beside them.
    pub folder: String,
    pub tracks: Tracks,
    pub marks: Marks,
    pub items_end: f64,
    /// [`Song::longer`].
    pub longer: Vec<(TrackId, f64)>,
    pub selection: Option<(f64, f64)>,
    /// The sound files it plays, as it names them (beside it, or by their
    /// whole path): never rendered over.
    pub media: Vec<String>,
    /// Changes with anything in the song.
    pub key: u64,
}

impl SongNow {
    /// As [`plan`](crate::plan) reads it.
    pub fn song(&self) -> Song<'_> {
        Song {
            title: &self.title,
            tracks: &self.tracks,
            marks: &self.marks,
            items_end: self.items_end,
            longer: &self.longer,
            selection: self.selection,
        }
    }
}

/// One mix rendering, from where it started, block after block.
pub trait Mixing {
    /// Plug-ins that stopped while playing this copy, by track and time.
    fn losses(&self) -> &[String] {
        &[]
    }
    /// The effects heard in this copy that didn't run, in the words of
    /// [`warnings`](Self::warnings); the master's blocks each with its number.
    fn unavailable(&self) -> Vec<(Option<u64>, String)> {
        Vec::new()
    }
    /// What this copy plays without though it plays on (an amp whose
    /// speaker isn't on this computer): said beside the losses.
    fn warnings(&self) -> Vec<String> {
        Vec::new()
    }
    /// The next `frames` frames, interleaved stereo, appended to `out`.
    ///
    /// # Errors
    ///
    /// The graph couldn't render (a plug-in, the device).
    fn render(&mut self, frames: u64, out: &mut Vec<f32>) -> Result<(), String>;
}

/// One mix rendering, with points of it tapped in time with it: every
/// stem of a render in one pass, as REAPER renders stems.
pub trait TappedMixing: Mixing {
    /// What each point heard over the `frames` just rendered, in the order
    /// they were asked for, interleaved stereo: frame k of each is frame k
    /// of the mix.
    fn tapped(&mut self, frames: usize) -> Vec<Vec<f32>>;

    /// What the point asked for as number `point` plays without
    /// ([`Mixing::warnings`]): of what's heard in it, not of the whole mix.
    fn tapped_warnings(&self, point: usize) -> Vec<String> {
        let _ = point;
        self.warnings()
    }
}

/// What renders and listens play the song through.
pub trait Mixdown: Send + Sync {
    /// Frames a second it renders at: the engine's rate.
    fn rate(&self) -> u32;

    /// The song as it is now.
    fn song(&self) -> SongNow;

    /// The sound file at `path` (from the song's folder, or a whole path),
    /// interleaved stereo at `rate`; a mono one on both sides.
    ///
    /// # Errors
    ///
    /// This mix reads no files (unless it says otherwise), or that one
    /// isn't there, doesn't read, or is over [`MAX_SOUND_S`](crate::MAX_SOUND_S).
    fn sound_file(&self, path: &str, rate: u32) -> Result<Vec<f32>, String> {
        let _ = rate;
        Err(alloc::format!("{path}: this mix reads no files"))
    }

    /// A fresh mix of the song as it is now, hearing `hears` (the master,
    /// some tracks soloed as the solo buttons would, or one point of the
    /// mix), playing from `from` seconds. Nothing past `upto` is asked for,
    /// so what only sounds after it may be left out.
    ///
    /// # Errors
    ///
    /// What it hears can't be heard (a point it can't tap), or the mix
    /// couldn't be made.
    fn start(&self, hears: &Hears, from: f64, upto: f64) -> Result<Box<dyn Mixing>, String>;

    /// What's between the sounds asked for and the master, read off the song
    /// as it is now ([`crate::TraceSound`]).
    ///
    /// # Errors
    ///
    /// The request's own refusal, a track that isn't there, and a mix that
    /// has no mixer to read.
    fn trace(&self, asked: &crate::TraceSound) -> Result<crate::SoundTraced, crate::ListenError> {
        let _ = asked;
        Err(crate::ListenError::NotYet {
            why: "this mix has no mixer to read".into(),
        })
    }

    /// Whether something is soloed now. The master is what is heard, so it
    /// has the solo; a point is written whatever is soloed: the two aren't
    /// one mix then.
    fn soloed(&self) -> bool {
        false
    }

    /// A fresh mix of the song playing from `from`, with each of `points`
    /// tapped in time with it, keeping its last `keep` frames (read after
    /// each render of at most that many). `mix`: whether the master is
    /// wanted too; if not, only what the points hear need play, and what the
    /// mix renders is not the song. A point sounds the same either way, to
    /// the sample. A mix that can't
    /// tap them says why, and each point is rendered alone instead. As in
    /// [`start`](Self::start), nothing past `upto` is asked for.
    ///
    /// # Errors
    ///
    /// A point it can't tap; the mix couldn't be made.
    fn start_tapped(&self, points: &[crate::Point], mix: bool, from: f64, upto: f64, keep: usize) -> Result<Box<dyn TappedMixing>, String> {
        let _ = (points, mix, from, upto, keep);
        Err("this mix taps nothing".into())
    }

    /// Each track's audio read straight from its items' files, mono at
    /// `rate`, from 0 s: where each item plays, its offset, rate, stretch
    /// markers, fades and gain; before effects and faders. And the beat grid.
    ///
    /// # Errors
    ///
    /// This mix doesn't read files (unless it says otherwise), or one
    /// couldn't be read.
    /// What [`stems`](Mixdown::stems) reads changes with this: the items,
    /// the tempo, the tracks (an analysis kept is keyed on it).
    fn content_key(&self) -> u64 {
        self.song().key
    }

    /// Whether an analysis is kept beside the song: it has a folder of its
    /// own (a session), not a working folder.
    fn keeps_analysis(&self) -> bool {
        false
    }

    fn stems(&self, rate: u32) -> Result<Stems, String> {
        let _ = rate;
        Err("this mix doesn't read its items' files".into())
    }
}

/// Every track's audio as [`Mixdown::stems`] reads it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stems {
    pub rate: u32,
    /// Where each beat starts, seconds (beat 0 at 0 s), to the song's end.
    pub beats: Vec<f64>,
    pub tracks: Vec<Stem>,
}

/// One track's audio, mono.
#[derive(Debug, Clone, PartialEq)]
pub struct Stem {
    pub track: track::TrackId,
    pub name: String,
    pub samples: Vec<f32>,
}

/// What a live tap heard, as the engine playing the song keeps it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TapHeard {
    /// Audio heard since it opened (not silence), seconds.
    pub heard_s: f64,
    /// Heard in the last half second: the song plays through the point.
    pub receiving: bool,
    /// Blocks that went over frames no one read.
    pub dropped_blocks: u64,
    /// Its last frames, interleaved stereo at `rate`, oldest first.
    pub samples: Vec<f32>,
    pub rate: u32,
}

/// **Where live taps are fed from**: the engine that plays the song, which
/// copies a point of its mix out of the audio thread while it plays. The
/// listening service keeps the rule for opening and closing them
/// ([`crate::LiveTaps`]) and measures what they heard; a test provides one
/// of its own.
pub trait LiveTapping: Send + Sync {
    /// Start copying `point` out, keeping its last `keep_s` seconds.
    ///
    /// # Errors
    ///
    /// The point can't be tapped (a track the song hasn't).
    fn open(&self, point: &crate::Point, keep_s: f64) -> Result<(), String>;

    /// Stop; one that isn't open changes nothing.
    fn close(&self, point: &crate::Point);

    /// What `point`'s tap heard, its last `seconds` at most; `None` when it
    /// isn't open.
    fn heard(&self, point: &crate::Point, seconds: f64) -> Option<TapHeard>;
}
