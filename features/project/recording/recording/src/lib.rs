//! Recording, as a contract: how the project records (its settings, which
//! the document keeps), the states of a recording in progress, and what a
//! finished one becomes. The recorder that captures the audio is an
//! implementation, not here.
//!
//! - **Arming, inputs and monitoring are the mixer's** (`mixer::Strip`'s
//!   `armed`, `input`, `monitoring`; `MixerAction::SetRecordArm`,
//!   `SetInput`, `SetMonitoring`: old `TRACK_ARM`). This crate reads them:
//!   [`hears_input`] is when a track's input is heard.
//! - [`RecordingSettings`] (document state): the [`RecordMode`] (normal,
//!   punch in and out of a time selection, loop record), where each take
//!   goes ([`LanePolicy`]), the [`PreRoll`] (on or off, its length, and
//!   the count-in), the [`PostRoll`] (on or off, its length), and the
//!   [`Compensation`] set by hand. [`RecordingAction`] and
//!   [`RecordingSettings::apply`]: what anyone can change, and when it's
//!   refused.
//! - [`InProgress`]: a recording while it runs: led in ([`Phase::Lead`]:
//!   pre-roll, with the count-in if on), [`Phase::Recording`] a pass, or
//!   punched out (stopped by itself when the post-roll after the punch has
//!   played: [`InProgress::post_roll_done`]); each loop wrap closes a pass
//!   and opens the next. Driven by
//!   the transport's [`Event`]s, through [`InProgress::start`] and
//!   [`InProgress::on`], and refused with [`RecordingError`].
//! - [`Finished`] and [`Finished::takes`]: what a recording becomes, as
//!   ordinary values: one file per armed track ([`take_file_name`]) and a
//!   take per pass ([`Take`]), each an audio item over its pass, moved
//!   earlier by the input latency ([`Compensation`]). [`Take::add_item`] is
//!   the item action (of the kind the recorder names); [`Take::place`]
//!   puts it on a lane of its track: the one [`choose_take_lane`] picks
//!   among the track's take lanes (comping's), or a new lane made by
//!   comping's own `add_lane`, and the item's `lane` set.
//!
//! - MIDI into what's there: [`MidiMerge`] is where a MIDI track's notes
//!   go, [`InputQuantize`] the grid they're recorded to (each keeps when it
//!   was played), [`LiveNote`] one as it's played.
//! - [`Recorder`] and [`RecorderAction`]: starting and stopping a
//!   recording (old `TRANSPORT_RECORD`), the engine's state, not the
//!   document's.
//!
//! Old Studio: `daw/standalone/src/recording.rs`, `daw-proto`'s
//! `transport.rs` (`RecordMode`) and `preroll.rs`, at `6985ad98f`.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use comping::{Comping, CompingAction, Lane, LaneId};
use item::{Item, ItemAction, ItemId, KindData};
use mixer::Strip;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

mod punch;
mod recorder;

pub use self::punch::{Laned, PUNCH_CROSSFADE, Recorded, laned, new_comp_name, plays_after};
/// How a take's samples are kept in its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Depth {
    /// 16-bit, dithered.
    Pcm16,
    Pcm24,
    #[default]
    Float32,
}

impl Depth {
    pub fn bits(self) -> u16 {
        match self {
            Depth::Pcm16 => 16,
            Depth::Pcm24 => 24,
            Depth::Float32 => 32,
        }
    }
}

/// Whole seconds of 32-bit float audio at the armed channel count.
pub fn seconds_left(bytes: u64, rate: u32, channels: u64) -> Option<u64> {
    take_seconds_left(bytes, rate, channels, Depth::Float32)
}

/// Whole seconds at the number of bytes the writer packs for each sample.
pub fn take_seconds_left(bytes: u64, rate: u32, channels: u64, depth: Depth) -> Option<u64> {
    bytes.checked_div(channels.checked_mul(u64::from(depth.bits() / 8))?.checked_mul(u64::from(rate))?)
}

/// When the metronome clicks round a recording. A click on a track of the
/// song's own is that track's, and plays as it's mixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClickWhen {
    /// Whenever it's on.
    #[default]
    Always,
    /// The bar counted in before recording, and nothing after.
    CountIn,
    /// The whole pre-roll, and nothing after.
    PreRoll,
    /// From where recording starts.
    Recording,
}

impl ClickWhen {
    pub const ALL: [ClickWhen; 4] = [ClickWhen::Always, ClickWhen::CountIn, ClickWhen::PreRoll, ClickWhen::Recording];

    /// The word it's saved as.
    pub fn word(self) -> &'static str {
        match self {
            ClickWhen::Always => "always",
            ClickWhen::CountIn => "count-in",
            ClickWhen::PreRoll => "pre-roll",
            ClickWhen::Recording => "recording",
        }
    }

    /// Between which seconds it clicks, for a recording from `record_from`
    /// played from `play_from`, a measure `measure` long there; none: on
    /// every beat.
    pub fn between(self, play_from: f64, record_from: f64, measure: f64) -> Option<(f64, f64)> {
        match self {
            ClickWhen::Always => None,
            ClickWhen::CountIn => Some(((record_from - measure).max(play_from), record_from)),
            ClickWhen::PreRoll => Some((play_from, record_from)),
            ClickWhen::Recording => Some((record_from, LAST)),
        }
    }
}

/// Past any song's end, seconds.
const LAST: f64 = 1e9;

pub use self::recorder::{Recorder, RecorderAction, RecorderContext, RecorderStep, recorder_action_schema};

/// What recording does with time.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum RecordMode {
    /// From where it starts to where it stops.
    #[default]
    Normal,
    /// Only between `start` and `end` (seconds): auto-punch on a time
    /// selection (old `RecordMode::TimeSelection`).
    Punch { start: f64, end: f64 },
    /// Round `start` to `end` until stopped, each pass a new take.
    Loop { start: f64, end: f64 },
}

impl RecordMode {
    /// Where a recording started at `at` seconds begins to capture.
    pub fn records_from(&self, at: f64) -> f64 {
        match *self {
            RecordMode::Normal => at,
            RecordMode::Punch { start, .. } => start.max(at),
            RecordMode::Loop { start, .. } => start,
        }
    }
}

impl RecordMode {
    fn range(&self) -> Option<(f64, f64)> {
        match *self {
            RecordMode::Normal => None,
            RecordMode::Punch { start, end } | RecordMode::Loop { start, end } => Some((start, end)),
        }
    }
}

/// Which lane a new take goes on (old `TakeLanePolicy`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LanePolicy {
    /// The first take lane empty over the take, else a new one: the verse's
    /// takes sit beside the intro's.
    #[default]
    LowestFree,
    /// A new lane every pass (a track with no takes yet uses its first).
    AlwaysNew,
}

/// Where a MIDI track's notes go as they're recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MidiMerge {
    /// Each pass its own take, as audio's.
    #[default]
    NewTake,
    /// Into the item playing there, beside the notes it has.
    Overdub,
    /// Into the item playing there, in place of what it has where it was
    /// recorded.
    Replace,
    /// As `Replace`, but only where something was played: the bars left
    /// alone keep their notes.
    TouchReplace,
}

/// How notes are moved to the grid as they're recorded. Each keeps when it
/// was played, so it can be put back there.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct InputQuantize {
    /// Ticks between grid points (960 a quarter note, 240 a sixteenth).
    pub grid: i64,
    /// 0 (straight) to 1 (a shuffle): how late every second point is.
    #[serde(default)]
    pub swing: f64,
    /// 0 (as played) to 1 (on the grid).
    #[serde(default = "whole")]
    pub strength: f64,
}

fn whole() -> f64 {
    1.0
}

impl InputQuantize {
    fn is_valid(&self) -> bool {
        let share = |value: f64| (0.0..=1.0).contains(&value);
        self.grid >= 1 && share(self.swing) && share(self.strength)
    }
}

/// A note being recorded now, for a screen to draw as it's played; the
/// document gets it when the recording stops.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LiveNote {
    pub track: TrackId,
    /// Project seconds.
    pub start: f64,
    /// Where it was let go; none while it's held.
    pub end: Option<f64>,
    pub pitch: u8,
    pub velocity: u8,
}

/// How long playback runs before recording starts, in measures, whether
/// it runs at all, and whether the click counts it in. Old `pre_roll_*`
/// actions: half a measure, one, two, doubled, halved.
///
/// `on` is the switch the Record toolbar shows (it took the place of the
/// title bar's count-in button): off, recording starts where it starts,
/// whatever `measures` says. A document from before the switch has none:
/// it reads as on when it had a length, as it played then.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(from = "StoredPreRoll")]
pub struct PreRoll {
    /// Whether playback starts the pre-roll before recording.
    pub on: bool,
    pub measures: f64,
    /// Click through the pre-roll, metronome on or off.
    pub count_in: bool,
}

/// A [`PreRoll`] as written, `on` left out by a document from before it.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
struct StoredPreRoll {
    #[serde(default)]
    on: Option<bool>,
    #[serde(default)]
    measures: f64,
    #[serde(default)]
    count_in: bool,
}

impl From<StoredPreRoll> for PreRoll {
    fn from(stored: StoredPreRoll) -> PreRoll {
        PreRoll {
            on: stored.on.unwrap_or(stored.measures > 0.0),
            measures: stored.measures,
            count_in: stored.count_in,
        }
    }
}

impl PreRoll {
    /// How long the lead runs, in measures: none while off.
    pub fn lead_measures(&self) -> f64 {
        if self.on { self.measures } else { 0.0 }
    }
}

/// How long playback runs on past a punch's end before it stops, in
/// measures, and whether it does (REAPER's post-roll). Off, a punch plays
/// on until it's stopped by hand.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct PostRoll {
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub measures: f64,
}

impl PostRoll {
    /// How long playback runs on past the punch, in measures, or none: off,
    /// it isn't stopped.
    pub fn tail_measures(&self) -> Option<f64> {
        self.on.then_some(self.measures)
    }
}

/// The longest pre-roll, in measures.
pub const MAX_PRE_ROLL: f64 = 16.0;
/// The longest post-roll, in measures.
pub const MAX_POST_ROLL: f64 = 16.0;
/// The shortest pre-roll halving reaches, in measures (an eighth).
pub const MIN_PRE_ROLL: f64 = 0.125;
/// The furthest a recording is moved by hand, in frames either way: a
/// second at 192 kHz.
pub const MAX_OFFSET: i32 = 192_000;

/// How far recorded audio is moved earlier, in frames: the round trip the
/// devices report (what was played out before it came back in), and a
/// correction set by hand. A value; the devices' part comes from
/// `audio-device`, the hand's from the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Compensation {
    #[serde(default)]
    pub input_frames: u32,
    #[serde(default)]
    pub output_frames: u32,
    /// Positive moves the recording earlier still.
    #[serde(default)]
    pub manual_frames: i32,
}

impl Compensation {
    /// Frames to move the recording earlier (negative: later).
    pub fn frames(&self) -> i64 {
        i64::from(self.input_frames) + i64::from(self.output_frames) + i64::from(self.manual_frames)
    }

    pub fn seconds(&self, rate: u32) -> f64 {
        self.frames() as f64 / f64::from(rate.max(1))
    }
}

/// How the project records: document state, undone like any other.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct RecordingSettings {
    #[serde(default)]
    pub mode: RecordMode,
    #[serde(default)]
    pub lanes: LanePolicy,
    #[serde(default)]
    pub pre_roll: PreRoll,
    #[serde(default)]
    pub post_roll: PostRoll,
    /// The correction set by hand, in frames ([`Compensation::manual_frames`]).
    #[serde(default)]
    pub offset_frames: i32,
    /// Where a MIDI track's notes go.
    #[serde(default)]
    pub midi_merge: MidiMerge,
    /// The grid MIDI is recorded to; none: as it's played.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_quantize: Option<InputQuantize>,
    /// When the metronome clicks round a recording.
    #[serde(default, skip_serializing_if = "is_always")]
    pub click: ClickWhen,
}

fn is_always(click: &ClickWhen) -> bool {
    *click == ClickWhen::Always
}

/// Everything anyone can change about how the project records. As JSON
/// `{"action": "set_record_mode", "mode": {"mode": "punch", "start": 4, "end": 12}}`.
///
/// Covers the old `FTS_SESSION_PRE_ROLL_*` actions (`set_pre_roll` for
/// half a measure, one and two; `double_pre_roll`, `halve_pre_roll`) and
/// the record mode and take-lane policy settings. Arming, inputs and
/// monitoring are `MixerAction`s (`TRACK_ARM`); starting and stopping
/// (`TRANSPORT_RECORD`) is the recorder's, not the document's
/// ([`RecorderAction`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RecordingAction {
    /// How recording starts and stops: freely, or by a punch or loop range.
    SetRecordMode { mode: RecordMode },
    /// Which lane a new take lands on.
    SetTakeLanePolicy { policy: LanePolicy },
    /// The pre-roll, in measures (0 is none, and turns it off).
    SetPreRoll { measures: f64 },
    /// The pre-roll twice as long.
    DoublePreRoll,
    /// The pre-roll half as long.
    HalvePreRoll,
    /// The pre-roll played before recording, or not. On with no length,
    /// it's a measure (a pre-roll leads by something).
    SetPreRollOn { on: bool },
    /// Count in before recording, or don't.
    SetCountIn { on: bool },
    /// The post-roll, in measures (0 is none, and turns it off).
    SetPostRoll { measures: f64 },
    /// Playback run on past a punch's end by the post-roll and then
    /// stopped, or not. On with no length, it's a measure.
    SetPostRollOn { on: bool },
    /// The correction set by hand, in frames.
    SetRecordOffset { frames: i32 },
    /// Where MIDI goes as it's recorded: a new take, or into the item
    /// playing there.
    SetMidiMerge { merge: MidiMerge },
    /// The grid MIDI is recorded to, each note keeping when it was played
    /// (`midi_item.restore_played` puts it back); none: as it's played.
    SetInputQuantize {
        #[serde(default)]
        quantize: Option<InputQuantize>,
    },
    /// When the metronome clicks round a recording: always, only the bar
    /// counted in, only the pre-roll, or only while recording.
    SetClickWhen { when: ClickWhen },
}

/// Why a recording action, or a step of a recording, was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum RecordingError {
    #[error("Only {seconds} seconds left on the recording drive. Confirm with recorder.record_anyway.")]
    LowSpace { seconds: u64 },
    /// Under [`Recorder::LEAST_SPACE`]: nobody can say to record anyway.
    #[error("the recording drive is full: {seconds} seconds are left, and a recording needs {least}", least = Recorder::LEAST_SPACE)]
    NoSpace { seconds: u64 },
    #[error("a punch or loop range runs forwards from 0: {start} to {end} doesn't")]
    BadRange { start: f64, end: f64 },
    #[error("a pre-roll is 0 to {MAX_PRE_ROLL} measures, not {measures}")]
    PreRollOutOfRange { measures: f64 },
    #[error("a post-roll is 0 to {MAX_POST_ROLL} measures, not {measures}")]
    PostRollOutOfRange { measures: f64 },
    #[error("a hand offset is at most {MAX_OFFSET} frames either way, not {frames}")]
    OffsetOutOfRange { frames: i32 },
    #[error("a grid is a tick or more, its swing and strength 0 to 1")]
    QuantizeOutOfRange,
    #[error("nothing was played to capture")]
    NothingCaptured,
    #[error("audio isn't kept before it's recorded: turn on \"Keep what you play\" in Settings, Recording")]
    NothingKept,
    #[error("no track here takes MIDI and none is armed: arm one, give one a MIDI input, or say which track")]
    NoMidiTrack,
    #[error("no track is armed to record")]
    NothingArmed,
    #[error("it's already recording")]
    AlreadyRecording,
    #[error("it isn't recording")]
    NotRecording,
    #[error("the punch ends at {end} s, before {at} s")]
    PunchPassed { at: f64, end: f64 },
    #[error("time went backwards, from {from} s to {to} s, without a loop")]
    Backwards { from: f64, to: f64 },
    /// A take's file couldn't be made, or writing it failed (a full disk, a
    /// folder gone): the recording stopped. What was whole on disk before
    /// that is in the project, as a stop leaves it.
    #[error("recording stopped: {path} couldn't be written: {why}")]
    Write { path: String, why: String },
    /// An armed track listens to an input the open device hasn't got.
    #[error("{track} listens to input {input}, and the open device has {there}")]
    NoSuchInput { track: String, input: u32, there: u32 },
    /// No device input can be recorded (the recorder isn't running).
    #[error("nothing can record here: {why}")]
    NoRecorder { why: String },
}

fn check_range(start: f64, end: f64) -> Result<(), RecordingError> {
    if start.is_finite() && end.is_finite() && 0.0 <= start && start < end {
        Ok(())
    } else {
        Err(RecordingError::BadRange { start, end })
    }
}

fn check_pre_roll(measures: f64) -> Result<f64, RecordingError> {
    if (0.0..=MAX_PRE_ROLL).contains(&measures) {
        Ok(measures)
    } else {
        Err(RecordingError::PreRollOutOfRange { measures })
    }
}

fn check_post_roll(measures: f64) -> Result<f64, RecordingError> {
    if (0.0..=MAX_POST_ROLL).contains(&measures) {
        Ok(measures)
    } else {
        Err(RecordingError::PostRollOutOfRange { measures })
    }
}

impl RecordingSettings {
    /// The settings after `action`, or why it's refused: a range that
    /// isn't one, a pre-roll outside 0 to [`MAX_PRE_ROLL`] (doubling past
    /// it, halving below [`MIN_PRE_ROLL`]), a post-roll outside 0 to
    /// [`MAX_POST_ROLL`], an offset past [`MAX_OFFSET`]. A pre- or
    /// post-roll that's on has a length: set to 0 it goes off, turned on
    /// with none it's a measure.
    pub fn apply(&self, action: &RecordingAction) -> Result<RecordingSettings, RecordingError> {
        let mut next = *self;
        match action {
            RecordingAction::SetRecordMode { mode } => {
                if let Some((start, end)) = mode.range() {
                    check_range(start, end)?;
                }
                next.mode = *mode;
            }
            RecordingAction::SetTakeLanePolicy { policy } => next.lanes = *policy,
            RecordingAction::SetPreRoll { measures } => {
                next.pre_roll.measures = check_pre_roll(*measures)?;
                next.pre_roll.on &= next.pre_roll.measures > 0.0;
            }
            RecordingAction::DoublePreRoll => {
                let doubled = if self.pre_roll.measures == 0.0 {
                    1.0
                } else {
                    self.pre_roll.measures * 2.0
                };
                next.pre_roll.measures = check_pre_roll(doubled)?;
            }
            RecordingAction::HalvePreRoll => {
                let halved = self.pre_roll.measures / 2.0;
                if halved < MIN_PRE_ROLL {
                    return Err(RecordingError::PreRollOutOfRange { measures: halved });
                }
                next.pre_roll.measures = halved;
            }
            RecordingAction::SetPreRollOn { on } => {
                next.pre_roll.on = *on;
                if *on && next.pre_roll.measures <= 0.0 {
                    next.pre_roll.measures = 1.0;
                }
            }
            RecordingAction::SetCountIn { on } => next.pre_roll.count_in = *on,
            RecordingAction::SetPostRoll { measures } => {
                next.post_roll.measures = check_post_roll(*measures)?;
                next.post_roll.on &= next.post_roll.measures > 0.0;
            }
            RecordingAction::SetPostRollOn { on } => {
                next.post_roll.on = *on;
                if *on && next.post_roll.measures <= 0.0 {
                    next.post_roll.measures = 1.0;
                }
            }
            RecordingAction::SetRecordOffset { frames } => {
                if frames.unsigned_abs() > MAX_OFFSET.unsigned_abs() {
                    return Err(RecordingError::OffsetOutOfRange { frames: *frames });
                }
                next.offset_frames = *frames;
            }
            RecordingAction::SetMidiMerge { merge } => next.midi_merge = *merge,
            RecordingAction::SetInputQuantize { quantize } => {
                if quantize.is_some_and(|quantize| !quantize.is_valid()) {
                    return Err(RecordingError::QuantizeOutOfRange);
                }
                next.input_quantize = *quantize;
            }
            RecordingAction::SetClickWhen { when } => next.click = *when,
        }
        Ok(next)
    }
}

impl RecordingSettings {
    /// The actions that take these settings to `to`, one per field that
    /// differs: how a project is built and cleared as actions.
    pub fn actions_to(&self, to: &RecordingSettings) -> Vec<RecordingAction> {
        let mut actions = Vec::new();
        if self.mode != to.mode {
            actions.push(RecordingAction::SetRecordMode { mode: to.mode });
        }
        if self.lanes != to.lanes {
            actions.push(RecordingAction::SetTakeLanePolicy { policy: to.lanes });
        }
        if self.pre_roll.measures != to.pre_roll.measures {
            actions.push(RecordingAction::SetPreRoll {
                measures: to.pre_roll.measures,
            });
        }
        if self.pre_roll.on != to.pre_roll.on {
            actions.push(RecordingAction::SetPreRollOn { on: to.pre_roll.on });
        }
        if self.pre_roll.count_in != to.pre_roll.count_in {
            actions.push(RecordingAction::SetCountIn { on: to.pre_roll.count_in });
        }
        if self.post_roll.measures != to.post_roll.measures {
            actions.push(RecordingAction::SetPostRoll {
                measures: to.post_roll.measures,
            });
        }
        if self.post_roll.on != to.post_roll.on {
            actions.push(RecordingAction::SetPostRollOn { on: to.post_roll.on });
        }
        if self.offset_frames != to.offset_frames {
            actions.push(RecordingAction::SetRecordOffset { frames: to.offset_frames });
        }
        if self.midi_merge != to.midi_merge {
            actions.push(RecordingAction::SetMidiMerge { merge: to.midi_merge });
        }
        if self.input_quantize != to.input_quantize {
            actions.push(RecordingAction::SetInputQuantize {
                quantize: to.input_quantize,
            });
        }
        if self.click != to.click {
            actions.push(RecordingAction::SetClickWhen { when: to.click });
        }
        actions
    }
}

/// Whether a track's input is heard now: armed, and monitoring on, or on
/// auto (tape-style) and not playing back, so heard while stopped and
/// while recording. REAPER's `I_RECMON` with arming.
pub fn hears_input(strip: &Strip, playing: bool, recording: bool) -> bool {
    strip.hears_input(playing, recording)
}

/// One pass of a recording, in project seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pass {
    pub start: f64,
    pub end: f64,
}

/// What a recording in progress is doing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Phase {
    /// Playing towards `record_from`: the pre-roll, clicked if `count_in`.
    Lead { record_from: f64, count_in: bool },
    /// Capturing pass number `pass` (from 1), begun at `since`.
    Recording { pass: u32, since: f64 },
    /// Past the punch's end: playing on, capturing nothing.
    PunchedOut,
}

/// What the transport tells a recording.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// Playback has reached `at` seconds.
    Reached { at: f64 },
    /// Playback jumped back from `from` to `to` (a loop).
    Wrapped { from: f64, to: f64 },
    /// Stopped at `at` seconds.
    Stop { at: f64 },
}

/// A recording while it runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct InProgress {
    pub mode: RecordMode,
    /// The tracks capturing, in track order.
    pub tracks: Vec<TrackId>,
    pub phase: Phase,
    /// Where it has got to, in project seconds.
    pub at: f64,
    /// The passes finished so far.
    pub passes: Vec<Pass>,
    /// Where playback stops by itself, project seconds: a punch's end and
    /// the post-roll after it, while the post-roll is on. None: it plays
    /// until it's stopped.
    #[serde(default)]
    pub stop_at: Option<f64>,
}

/// What a step of a recording leads to.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Running(InProgress),
    Finished(Finished),
}

/// Where a recording starts, before it's under way.
#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    pub recording: InProgress,
    /// Where to start playback: earlier than recording by the pre-roll.
    pub play_from: f64,
}

impl InProgress {
    /// Start recording `armed` tracks with `settings`, the transport at
    /// `at` seconds, a measure `measure_seconds` long there. Recording
    /// begins at `at` (normal), the punch's start, or the loop's; playback
    /// starts the pre-roll before that. Refused with no track armed, or
    /// after a punch's end.
    pub fn start(settings: &RecordingSettings, armed: Vec<TrackId>, at: f64, measure_seconds: f64) -> Result<Start, RecordingError> {
        if armed.is_empty() {
            return Err(RecordingError::NothingArmed);
        }
        if let RecordMode::Punch { end, .. } = settings.mode
            && at >= end
        {
            return Err(RecordingError::PunchPassed { at, end });
        }
        let record_from = settings.mode.records_from(at);
        let pre_roll = settings.pre_roll.lead_measures() * measure_seconds;
        let stop_at = match (settings.mode, settings.post_roll.tail_measures()) {
            (RecordMode::Punch { end, .. }, Some(measures)) => Some(end + measures * measure_seconds),
            (RecordMode::Normal | RecordMode::Punch { .. } | RecordMode::Loop { .. }, _) => None,
        };
        let play_from = match settings.mode {
            // A punch already under way starts at once.
            RecordMode::Punch { .. } if at >= record_from => at,
            RecordMode::Normal | RecordMode::Punch { .. } | RecordMode::Loop { .. } => (record_from - pre_roll).max(0.0),
        };
        let phase = if play_from >= record_from {
            Phase::Recording {
                pass: 1,
                since: record_from,
            }
        } else {
            Phase::Lead {
                record_from,
                count_in: settings.pre_roll.count_in,
            }
        };
        Ok(Start {
            recording: InProgress {
                mode: settings.mode,
                tracks: armed,
                phase,
                at: play_from,
                passes: Vec::new(),
                stop_at,
            },
            play_from,
        })
    }

    /// The recording after `event`: the lead ends where recording starts, a
    /// punch closes its pass at its end, a wrap closes a pass and opens the
    /// next, a stop closes the last and finishes. Refused when time goes
    /// backwards without a wrap.
    pub fn on(&self, event: Event) -> Result<Step, RecordingError> {
        let mut next = self.clone();
        match event {
            Event::Reached { at } => {
                if at < self.at {
                    return Err(RecordingError::Backwards { from: self.at, to: at });
                }
                next.at = at;
                next.advance();
            }
            Event::Wrapped { from, to } => {
                next.at = from;
                next.advance();
                if let Phase::Recording { pass, since } = next.phase {
                    next.passes.push(Pass { start: since, end: from });
                    next.phase = Phase::Recording { pass: pass + 1, since: to };
                }
                next.at = to;
            }
            Event::Stop { at } => {
                if at < self.at {
                    return Err(RecordingError::Backwards { from: self.at, to: at });
                }
                next.at = at;
                next.advance();
                if let Phase::Recording { since, .. } = next.phase
                    && at > since
                {
                    next.passes.push(Pass { start: since, end: at });
                }
                return Ok(Step::Finished(Finished {
                    tracks: next.tracks,
                    passes: next.passes,
                }));
            }
        }
        Ok(Step::Running(next))
    }

    /// Move the phase on to `self.at`.
    fn advance(&mut self) {
        if let Phase::Lead { record_from, .. } = self.phase
            && self.at >= record_from
        {
            self.phase = Phase::Recording {
                pass: 1,
                since: record_from,
            };
        }
        if let (Phase::Recording { since, .. }, RecordMode::Punch { end, .. }) = (self.phase, self.mode)
            && self.at >= end
        {
            self.passes.push(Pass { start: since, end });
            self.phase = Phase::PunchedOut;
        }
    }

    /// Whether it's capturing now.
    pub fn capturing(&self) -> bool {
        matches!(self.phase, Phase::Recording { .. })
    }

    /// Whether playback has run on past the punch by the post-roll: the
    /// recording is to be stopped now, at `at` seconds.
    pub fn post_roll_done(&self, at: f64) -> bool {
        self.stop_at.is_some_and(|stop| at >= stop)
    }

    /// Whether the click should sound now for the count-in.
    pub fn counting_in(&self) -> bool {
        matches!(self.phase, Phase::Lead { count_in: true, .. })
    }
}

/// A recording, done: the tracks it captured and its passes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Finished {
    pub tracks: Vec<TrackId>,
    pub passes: Vec<Pass>,
}

/// Song-wide identity of a recorded pass, independent of lane names and
/// editing groups. The first item placed for the pass supplies its unique
/// number. The other items retain it even if the first is removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PassId(pub ItemId);

impl PassId {
    /// Imported and older items need not belong to a known pass.
    pub fn of(item: &Item) -> Option<Self> {
        let item::KindValue::Text(value) = item.data.get("recording_pass")? else {
            return None;
        };
        Some(Self(ItemId(value.parse().ok()?)))
    }

    pub fn stamp(self, item: &mut Item) {
        // Kind numbers are floating point. Keep every bit of the id.
        let ItemId(number) = self.0;
        item.data.insert("recording_pass".into(), item::KindValue::Text(number.to_string()));
    }
}

/// That a take came back by itself: its recording was cut short (the app
/// ended), and it was put in its song as that opened. It says so till
/// somebody keeps it, or takes it away.
const RECOVERED: &str = "recording_recovered";

/// Whether `item` is a take put back that nobody has looked at yet.
pub fn is_recovered(item: &Item) -> bool {
    item.data.contains_key(RECOVERED)
}

/// `item`'s own fields, marked as put back or no longer.
pub fn recovered(data: &KindData, back: bool) -> KindData {
    let mut data = data.clone();
    if back {
        data.insert(RECOVERED.into(), item::KindValue::Flag(true));
    } else {
        data.remove(RECOVERED);
    }
    data
}

/// The runs of silence in place of what a take lost, (frame, count) in it.
pub fn gaps_of(item: &Item) -> Vec<(u64, u64)> {
    let Some(item::KindValue::Text(gaps)) = item.data.get("recording_gaps") else {
        return Vec::new();
    };
    // `[[96,480],[9600,64]]`: its numbers, two by two.
    let mut numbers = gaps
        .split(|letter: char| !letter.is_ascii_digit())
        .filter_map(|number| number.parse().ok());
    core::iter::from_fn(|| Some((numbers.next()?, numbers.next()?))).collect()
}

/// One take a finished recording leaves: a pass of one track's file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Take {
    /// Runs of substitute silence as (frame within the take, frame count).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<(u64, u64)>,
    pub track: TrackId,
    /// The file the track was captured to, by the media id it's opened as.
    pub media: String,
    /// Which pass, from 1.
    pub pass: u32,
    /// Where it sits, in project seconds.
    pub position: f64,
    pub length: f64,
    /// Where in the file it starts, in seconds, the compensation included.
    pub offset: f64,
}

impl Take {
    /// The take as an item `id` of `kind` with that kind's `data` (for
    /// audio, `audio_item::KIND` and `AudioItem::new(&take.media).to_data()`:
    /// the recorder's to say, so the project needn't know the kinds): the
    /// action that puts it on its track. Which lane it sits on is
    /// comping's, by [`choose_take_lane`].
    pub fn add_item(&self, id: ItemId, kind: &str, data: KindData) -> ItemAction {
        let item = Item {
            offset: self.offset,
            data,
            ..Item::new(id, self.track, kind, self.position, self.length)
        };
        ItemAction::AddItem { item }
    }
}

/// Where a take goes, as actions: comping's new lane for it if no take
/// lane is free (to run on the take's track: `project::lanes::LaneAction`
/// with `Owner::Track(take.track)`), then the item on its lane.
#[derive(Debug, Clone, PartialEq)]
pub struct Placement {
    pub lane: Option<CompingAction>,
    pub item: ItemAction,
}

impl Take {
    /// The take placed on its track's lanes by `policy`
    /// ([`choose_take_lane`]): its take lanes are the track's lanes whose
    /// names aren't a comp's or the edit's ([`names_a_comp_or_edit`]), what's
    /// on them its items there (`on_track`). With none free, a new lane
    /// `new_lane`, named one past the take lanes ([`next_take_lane_name`]).
    #[expect(
        clippy::too_many_arguments,
        reason = "a placement is asked for by its parts, as the callers have them"
    )]
    pub fn place<'a>(
        &self,
        id: ItemId,
        kind: &str,
        data: KindData,
        lanes: &Comping,
        on_track: impl IntoIterator<Item = &'a Item>,
        policy: LanePolicy,
        new_lane: LaneId,
    ) -> Placement {
        let take_lanes: Vec<&Lane> = lanes.lanes().iter().filter(|lane| !names_a_comp_or_edit(&lane.name)).collect();
        let ids: Vec<LaneId> = take_lanes.iter().map(|lane| lane.id).collect();
        let occupied: Vec<(LaneId, f64, f64)> = on_track
            .into_iter()
            .filter(|item| item.track == self.track)
            .filter_map(|item| Some((item.lane?, item.position, item.end())))
            .collect();
        let span = (self.position, self.position + self.length);
        let (lane, on) = match choose_take_lane(&ids, &occupied, span, policy) {
            LaneChoice::Existing(lane) => (None, lane),
            LaneChoice::New => {
                let names: Vec<&str> = take_lanes.iter().map(|lane| lane.name.as_str()).collect();
                let lane = Lane::new(new_lane, next_take_lane_name(&names));
                (Some(CompingAction::AddLane { lane, at: None }), new_lane)
            }
        };
        self.on_lane(id, kind, data, on, lane)
    }

    /// The take placed on the lane of its track called `name`, free over it
    /// ([`pass_lane_names`]), or on a new one, `new_lane`, called that.
    #[expect(
        clippy::too_many_arguments,
        reason = "a placement is asked for by its parts, as the callers have them"
    )]
    pub fn place_on<'a>(
        &self,
        id: ItemId,
        kind: &str,
        data: KindData,
        lanes: &Comping,
        on_track: impl IntoIterator<Item = &'a Item>,
        name: &str,
        new_lane: LaneId,
    ) -> Placement {
        let span = (self.position, self.position + self.length);
        let busy: Vec<LaneId> = on_track
            .into_iter()
            .filter(|item| item.track == self.track && overlap((item.position, item.end()), span))
            .filter_map(|item| item.lane)
            .collect();
        let there = lanes.lanes().iter().find(|lane| lane.name == name && !busy.contains(&lane.id));
        let (lane, on) = match there {
            Some(lane) => (None, lane.id),
            None => {
                let lane = Lane::new(new_lane, name);
                (Some(CompingAction::AddLane { lane, at: None }), new_lane)
            }
        };
        self.on_lane(id, kind, data, on, lane)
    }

    fn on_lane(&self, id: ItemId, kind: &str, data: KindData, on: LaneId, lane: Option<CompingAction>) -> Placement {
        let ItemAction::AddItem { mut item } = self.add_item(id, kind, data) else {
            unreachable!("add_item adds an item")
        };
        item.lane = Some(on);
        Placement {
            lane,
            item: ItemAction::AddItem { item },
        }
    }
}

/// What the lane of each pass (its start and end, in order) is called on
/// every one of `tracks` (their lanes and items), recorded together: a kit
/// is comped by its lanes' names, so a pass has the same one on every mic,
/// however many takes each had before. [`choose_take_lane`]'s choice, a
/// lane free only when it is on all of them.
pub fn pass_lane_names(tracks: &[(&Comping, &[Item])], passes: &[(f64, f64)], policy: LanePolicy) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut occupied: Vec<(String, f64, f64)> = Vec::new();
    for (lanes, items) in tracks {
        for lane in lanes.lanes().iter().filter(|lane| !names_a_comp_or_edit(&lane.name)) {
            if !lane.name.trim().is_empty() && !names.contains(&lane.name) {
                names.push(lane.name.clone());
            }
            let on = items.iter().filter(|item| item.lane == Some(lane.id));
            occupied.extend(on.map(|item| (lane.name.clone(), item.position, item.end())));
        }
    }
    passes
        .iter()
        .map(|&(start, end)| {
            let called: Vec<&str> = names.iter().map(String::as_str).collect();
            let busy: Vec<(&str, f64, f64)> = occupied.iter().map(|(name, start, end)| (name.as_str(), *start, *end)).collect();
            let name = match choose_take_lane(&called, &busy, (start, end), policy) {
                LaneChoice::Existing(name) => String::from(name),
                LaneChoice::New => next_take_lane_name(&called),
            };
            occupied.push((name.clone(), start, end));
            if !names.contains(&name) {
                names.push(name.clone());
            }
            name
        })
        .collect()
}

impl Finished {
    /// Every take: per track, per pass, from the file `media(track)` gives.
    /// The file starts where the first pass does, so a pass's offset into
    /// it is how far it is from the first, plus `compensation` (the file
    /// holds the round trip's latency at its start). Empty passes leave
    /// nothing.
    pub fn takes(&self, media: impl Fn(TrackId) -> String, compensation: &Compensation, rate: u32) -> Vec<Take> {
        let shift = compensation.seconds(rate);
        let mut into_file = 0.0;
        let mut offsets = Vec::new();
        for pass in &self.passes {
            offsets.push(into_file);
            into_file += pass.end - pass.start;
        }
        self.tracks
            .iter()
            .flat_map(|track| {
                let file = media(*track);
                self.passes
                    .iter()
                    .zip(&offsets)
                    .enumerate()
                    .filter(|(_, (pass, _))| pass.end > pass.start)
                    .map(move |(n, (pass, offset))| Take {
                        gaps: Vec::new(),
                        track: *track,
                        media: file.clone(),
                        pass: n as u32 + 1,
                        position: pass.start,
                        length: pass.end - pass.start,
                        offset: (offset + shift).max(0.0),
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }
}

/// Two spans closer than this are touching, not overlapping (seconds).
const EPSILON: f64 = 1e-6;

/// Whether two spans share more than a touch.
fn overlap((a, b): (f64, f64), (from, to): (f64, f64)) -> bool {
    a < to - EPSILON && b > from + EPSILON
}

/// Which lane a take goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LaneChoice<L> {
    /// This lane, already there.
    Existing(L),
    /// A new lane after the last.
    New,
}

/// The lane for a take over `span` (seconds), given a track's take lanes
/// in order (comps and the drum editor's lane left out) and what's on them
/// (`(lane, start, end)`), by `policy`. Old Studio's `choose_take_lane`,
/// over any lane id instead of a lane's index.
pub fn choose_take_lane<L: Copy + PartialEq>(
    take_lanes: &[L],
    occupied: &[(L, f64, f64)],
    span: (f64, f64),
    policy: LanePolicy,
) -> LaneChoice<L> {
    let empty_over = |lane: L, span: (f64, f64)| !occupied.iter().any(|&(on, start, end)| on == lane && overlap((start, end), span));
    match policy {
        LanePolicy::LowestFree => take_lanes
            .iter()
            .copied()
            .find(|lane| empty_over(*lane, span))
            .map_or(LaneChoice::New, LaneChoice::Existing),
        LanePolicy::AlwaysNew => {
            let all = (f64::NEG_INFINITY, f64::INFINITY);
            match take_lanes.first() {
                Some(first) if take_lanes.iter().all(|lane| empty_over(*lane, all)) => LaneChoice::Existing(*first),
                Some(_) => LaneChoice::New,
                None => LaneChoice::New,
            }
        }
    }
}

/// Whether a lane's name says it isn't a take lane: a comp's (`C1`, `C2`…,
/// `COMP`) or the drum editor's (`EDIT`), as REAPER files name them, or
/// the recording an edit is cut from (`Source`, `Takes`).
pub fn names_a_comp_or_edit(name: &str) -> bool {
    let name = name.trim();
    if ["comp", "edit", "source", "takes"]
        .iter()
        .any(|kept| name.eq_ignore_ascii_case(kept))
    {
        return true;
    }
    let mut chars = name.chars();
    matches!(chars.next(), Some('C' | 'c')) && !chars.as_str().is_empty() && chars.as_str().chars().all(|c| c.is_ascii_digit())
}

/// The name for a new take lane: one past the highest numbered of
/// `take_lane_names`, else one past how many there are.
pub fn next_take_lane_name(take_lane_names: &[&str]) -> String {
    let highest = take_lane_names.iter().filter_map(|name| name.trim().parse::<u32>().ok()).max();
    highest.unwrap_or(take_lane_names.len() as u32).saturating_add(1).to_string()
}

/// The file a track records to: `<track>-NN.wav`, its name made safe for
/// a file, with the first number `taken` says is free (on disk, or
/// earlier in this recording). Old Studio's `take_path`.
pub fn take_file_name(track_name: &str, taken: impl Fn(&str) -> bool) -> String {
    let safe: String = track_name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let stem = if safe.is_empty() { "Track" } else { safe.as_str() };
    (1_u32..10_000)
        .map(|n| format!("{stem}-{n:02}.wav"))
        .find(|name| !taken(name))
        .unwrap_or_else(|| format!("{stem}.wav"))
}

/// The JSON Schema of [`RecordingAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(RecordingAction)
}

#[cfg(test)]
mod tests;
