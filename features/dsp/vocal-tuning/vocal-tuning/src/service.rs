//! What needs the recording itself: hearing its notes, playing them tuned,
//! measuring how they came out. Worked out off the audio thread by whoever
//! implements [`Tuner`].

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use item::{ItemId, Items};
use media::MediaId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Note, NoteId, Proposed, Scale, Snap, Tuning, TuningAction, TuningError};

/// Work that needs the recording heard, and changes the document or the
/// disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TuningRequest {
    /// Hear audio items' takes (one voice at a time) and write down their
    /// notes: pitch, start, end, and how sure it is. An item already
    /// analysed keeps its notes and edits unless `again`. Nothing is moved.
    /// Items with nothing sung in them are answered in `silent`; refused
    /// only when that's all of them.
    AnalyseTakes {
        items: Vec<ItemId>,
        #[serde(default)]
        again: bool,
    },
    /// Write a take as it's tuned to a WAV file (32-bit float, at the
    /// recording's own rate and length): a full path to a file that isn't
    /// there yet.
    RenderTunedTake { id: ItemId, file: String },
}

/// What can be asked of a tuned take. Nothing changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TuningQuery {
    /// A take's notes: where each is, its pitch, how many cents it's off the
    /// nearest note, how sure that is, what's asked of it; and the scale
    /// they fit best.
    ListTunedNotes { id: ItemId },
    /// What a snap to a scale would do, note by note, and the notes a person
    /// should look at first. Nothing is moved. Without `snap`, natural
    /// settings on the scale the take fits best.
    ProposeTuning {
        id: ItemId,
        #[serde(default)]
        snap: Option<Snap>,
    },
    /// Render the take as it's tuned, hear it again, and say how far each
    /// note landed from where it was asked to be, and how much the colour of
    /// the voice changed.
    MeasureTuning { id: ItemId },
    /// The pitch and loudness sung, every 5 ms: what an editor draws.
    GetSungCurve { id: ItemId },
}

/// A note, as a list of them says it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Listed {
    #[serde(flatten)]
    pub note: Note,
    /// The nearest note's name, as sung: `A3`.
    pub name: String,
    /// How far it was sung from there, in cents: sharp is positive.
    pub cents: f64,
    /// Where it plays now, a MIDI note number, and the cents of that.
    pub plays_at: f64,
    pub plays_cents: f64,
}

/// A pitch as sung, every `hop` seconds of the recording from its start.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Curve {
    /// The recording it's of: the one the item plays as it's asked.
    #[serde(default)]
    pub source: String,
    pub hop: f64,
    /// MIDI note numbers; 0 where nothing's sung.
    pub pitch: Vec<f32>,
    /// Decibels.
    pub loudness: Vec<f32>,
}

/// How a note came out.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Measured {
    pub note: NoteId,
    /// Where it was asked to be, a MIDI note number, and where it's heard.
    pub asked: f64,
    pub heard: f64,
    /// The distance between them, in cents.
    pub off: f64,
}

/// What a [`TuningQuery`] is answered with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum TuningAnswer {
    Notes {
        scale: Option<Scale>,
        bypass: bool,
        notes: Vec<Listed>,
    },
    Proposal {
        snap: Snap,
        notes: Vec<Proposed>,
        doubtful: Vec<NoteId>,
    },
    Measured {
        notes: Vec<Measured>,
        /// The middle and the largest distance from what was asked, in cents.
        median: f64,
        most: f64,
        /// How much the sung moments' colour changed, in decibels: under 2
        /// is hard to hear.
        colour: f64,
    },
    Curve(Curve),
}

/// Why a take couldn't be worked on.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum TunerError {
    #[error(transparent)]
    Refused(TuningError),
    #[error("the recording couldn't be read: {why}")]
    Unreadable { why: String },
    #[error("nothing sung was heard in item {}", id.0)]
    NothingSung { id: ItemId },
    #[error("{file} couldn't be written: {why}")]
    Unwritten { file: String, why: String },
}

impl From<TuningError> for TunerError {
    fn from(why: TuningError) -> TunerError {
        TunerError::Refused(why)
    }
}

// conformance:none. One implementation, the grain plan: that any stretch of it
// plays the same samples as the whole, and that nothing allocates, are its own
// tests and the item player's.
/// A tuned take, ready to play. The audio thread only reads it.
pub trait TunedTake: core::fmt::Debug + Send + Sync {
    /// The first frame of the recording read to play on from frame `at`: a
    /// note heard just after it may have been sung before it.
    fn first_read(&self, at: i64) -> i64;

    /// The last frame of the recording read to play backwards from frame
    /// `at`: where an item played backwards reads down from.
    fn last_read(&self, at: i64) -> i64;

    /// Play frames `from..from + out.len()` of one channel into `out`, over
    /// what was there. `recording` fills a slice with that channel's frames
    /// from one on; `scratch` is any room to work in, 8192 or more. As
    /// real-time safe as `recording` is.
    fn render(&self, from: i64, out: &mut [f32], scratch: &mut [f32], recording: &mut dyn FnMut(i64, &mut [f32]));
}

// conformance:none. One implementation that hears real recordings; the fake
// answers what a test scripts. What it promises is tested on the engine and
// end to end over a song.
/// Hears takes and plays them tuned.
#[architect::service(fake)]
pub trait Tuner {
    /// Do `request` for items of `items`: the edits it comes to, for the
    /// caller to make as one step. Slow (it hears whole recordings).
    fn request(&self, items: Items, request: TuningRequest) -> Result<Vec<TuningAction>, TunerError>;

    /// Answer `query`. Slow the first time a recording is asked about.
    fn answer(&self, items: Items, query: TuningQuery) -> Result<TuningAnswer, TunerError>;

    /// `source` tuned, its frames at `rate`; none while the recording is
    /// still being heard, off the caller's thread (it plays as recorded
    /// meanwhile, and [`on_heard`](Tuner::on_heard) says when to ask again).
    #[traced(skip)]
    fn take(&self, source: MediaId, tuning: Tuning, rate: u32) -> Option<Arc<dyn TunedTake>>;

    /// [`take`](Tuner::take) of the song in `folder`, for one made ready to
    /// play next: heard now, on this thread, if it hasn't been. While it's
    /// held it's what `take` answers for that recording, whichever song is
    /// open. None if the recording can't be read.
    #[traced(skip)]
    fn take_ahead(&self, folder: String, source: MediaId, tuning: Tuning, rate: u32) -> Option<Arc<dyn TunedTake>>;

    /// `wake` called each time a recording [`take`](Tuner::take) waited for
    /// has been heard, on the thread that heard it.
    #[traced(skip)]
    #[fake(skip)]
    fn on_heard(&self, wake: Arc<dyn Fn() + Send + Sync>);

    /// How many recordings [`take`](Tuner::take) is waiting for.
    #[traced(skip)]
    fn pending(&self) -> usize;

    /// How many it has heard, or given up on, so far: whoever plays them
    /// compares it with the count it last followed.
    #[traced(skip)]
    fn ended(&self) -> u64;

    /// Wait (at most `most`) for them all, as an offline render does before
    /// it starts. Whether none is left.
    fn wait_heard(&self, most: core::time::Duration) -> bool;

    /// Where relative recordings are found from now on: the project's
    /// folder. Another folder's `Media/Lead.wav` is another recording, so
    /// what was heard in the last is let go of.
    fn set_folder(&self, folder: String);
}

/// The JSON Schema of [`TuningRequest`], for the command line's and MCP's lists.
pub fn request_schema() -> schemars::Schema {
    schemars::schema_for!(TuningRequest)
}

/// The JSON Schema of [`TuningQuery`].
pub fn query_schema() -> schemars::Schema {
    schemars::schema_for!(TuningQuery)
}
