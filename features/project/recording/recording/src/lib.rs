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
//!   goes ([`LanePolicy`]), the [`PreRoll`] and count-in, and the
//!   [`Compensation`] set by hand. [`RecordingAction`] and
//!   [`RecordingSettings::apply`]: what anyone can change, and when it's
//!   refused.
//! - [`InProgress`]: a recording while it runs: led in ([`Phase::Lead`]:
//!   pre-roll, with the count-in if on), [`Phase::Recording`] a pass, or
//!   punched out; each loop wrap closes a pass and opens the next. Driven by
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
use mixer::{Monitoring, Strip};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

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

/// How long playback runs before recording starts, in measures, and
/// whether the click counts it in. Old `pre_roll_*` actions: half a
/// measure, one, two, doubled, halved.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct PreRoll {
    pub measures: f64,
    /// Click through the pre-roll, metronome on or off.
    #[serde(default)]
    pub count_in: bool,
}

/// The longest pre-roll, in measures.
pub const MAX_PRE_ROLL: f64 = 16.0;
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
    /// The correction set by hand, in frames ([`Compensation::manual_frames`]).
    #[serde(default)]
    pub offset_frames: i32,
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
    SetRecordMode { mode: RecordMode },
    SetTakeLanePolicy { policy: LanePolicy },
    /// The pre-roll, in measures (0 is none).
    SetPreRoll { measures: f64 },
    DoublePreRoll,
    HalvePreRoll,
    SetCountIn { on: bool },
    /// The correction set by hand, in frames.
    SetRecordOffset { frames: i32 },
}

/// Why a recording action, or a step of a recording, was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum RecordingError {
    #[error("a punch or loop range runs forwards from 0: {start} to {end} doesn't")]
    BadRange { start: f64, end: f64 },
    #[error("a pre-roll is 0 to {MAX_PRE_ROLL} measures, not {measures}")]
    PreRollOutOfRange { measures: f64 },
    #[error("a hand offset is at most {MAX_OFFSET} frames either way, not {frames}")]
    OffsetOutOfRange { frames: i32 },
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

impl RecordingSettings {
    /// The settings after `action`, or why it's refused: a range that
    /// isn't one, a pre-roll outside 0 to [`MAX_PRE_ROLL`] (doubling past
    /// it, halving below [`MIN_PRE_ROLL`]), an offset past [`MAX_OFFSET`].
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
            RecordingAction::SetPreRoll { measures } => next.pre_roll.measures = check_pre_roll(*measures)?,
            RecordingAction::DoublePreRoll => {
                let doubled = if self.pre_roll.measures == 0.0 { 1.0 } else { self.pre_roll.measures * 2.0 };
                next.pre_roll.measures = check_pre_roll(doubled)?;
            }
            RecordingAction::HalvePreRoll => {
                let halved = self.pre_roll.measures / 2.0;
                if halved < MIN_PRE_ROLL {
                    return Err(RecordingError::PreRollOutOfRange { measures: halved });
                }
                next.pre_roll.measures = halved;
            }
            RecordingAction::SetCountIn { on } => next.pre_roll.count_in = *on,
            RecordingAction::SetRecordOffset { frames } => {
                if frames.unsigned_abs() > MAX_OFFSET.unsigned_abs() {
                    return Err(RecordingError::OffsetOutOfRange { frames: *frames });
                }
                next.offset_frames = *frames;
            }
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
        if self.pre_roll.count_in != to.pre_roll.count_in {
            actions.push(RecordingAction::SetCountIn { on: to.pre_roll.count_in });
        }
        if self.offset_frames != to.offset_frames {
            actions.push(RecordingAction::SetRecordOffset { frames: to.offset_frames });
        }
        actions
    }
}

/// Whether a track's input is heard now: armed, and monitoring on, or on
/// auto (tape-style) and not playing back, so heard while stopped and
/// while recording. REAPER's `I_RECMON` with arming.
pub fn hears_input(strip: &Strip, playing: bool, recording: bool) -> bool {
    strip.armed
        && strip.input.is_some()
        && match strip.monitoring {
            Monitoring::Off => false,
            Monitoring::On => true,
            Monitoring::Auto => recording || !playing,
        }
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
        let record_from = match settings.mode {
            RecordMode::Normal => at,
            RecordMode::Punch { end, .. } if at >= end => return Err(RecordingError::PunchPassed { at, end }),
            RecordMode::Punch { start, .. } => start.max(at),
            RecordMode::Loop { start, .. } => start,
        };
        let pre_roll = settings.pre_roll.measures * measure_seconds;
        let play_from = match settings.mode {
            // A punch already under way starts at once.
            RecordMode::Punch { .. } if at >= record_from => at,
            RecordMode::Normal | RecordMode::Punch { .. } | RecordMode::Loop { .. } => (record_from - pre_roll).max(0.0),
        };
        let phase = if play_from >= record_from {
            Phase::Recording { pass: 1, since: record_from }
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
            self.phase = Phase::Recording { pass: 1, since: record_from };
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

    /// Whether the click should sound now for the count-in.
    pub fn counting_in(&self) -> bool {
        matches!(self.phase, Phase::Lead { count_in: true, .. })
    }
}

/// Starting and stopping a recording (old `TRANSPORT_RECORD`): the
/// recorder's, not the document's. As JSON `{"action": "toggle_recording"}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RecorderAction {
    /// Record the armed tracks from where the transport is, by the
    /// project's settings ([`InProgress::start`]).
    StartRecording,
    /// End the recording where the transport is ([`Event::Stop`]).
    StopRecording,
    /// Start when idle, stop when recording: the record button.
    ToggleRecording,
}

/// What a recorder action led to.
#[derive(Debug, Clone, PartialEq)]
pub enum Recorded {
    Started(Start),
    Stopped(Finished),
}

impl RecorderAction {
    /// The action on the recording in progress, if any, with the transport
    /// at `at` seconds (a measure `measure_seconds` long there), or why
    /// it's refused: a start while recording, a stop while not, and what
    /// [`InProgress::start`] and [`InProgress::on`] refuse.
    pub fn apply(
        self,
        recording: Option<&InProgress>,
        settings: &RecordingSettings,
        armed: Vec<TrackId>,
        at: f64,
        measure_seconds: f64,
    ) -> Result<Recorded, RecordingError> {
        match (self, recording) {
            (RecorderAction::StartRecording, Some(_)) => Err(RecordingError::AlreadyRecording),
            (RecorderAction::StopRecording, None) => Err(RecordingError::NotRecording),
            (RecorderAction::StartRecording | RecorderAction::ToggleRecording, None) => {
                InProgress::start(settings, armed, at, measure_seconds).map(Recorded::Started)
            }
            (RecorderAction::StopRecording | RecorderAction::ToggleRecording, Some(recording)) => match recording.on(Event::Stop { at })? {
                Step::Finished(finished) => Ok(Recorded::Stopped(finished)),
                Step::Running(_) => unreachable!("a stop finishes the recording"),
            },
        }
    }
}

/// A recording, done: the tracks it captured and its passes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Finished {
    pub tracks: Vec<TrackId>,
    pub passes: Vec<Pass>,
}

/// One take a finished recording leaves: a pass of one track's file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Take {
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
pub fn choose_take_lane<L: Copy + PartialEq>(take_lanes: &[L], occupied: &[(L, f64, f64)], span: (f64, f64), policy: LanePolicy) -> LaneChoice<L> {
    let empty_over = |lane: L, (from, to): (f64, f64)| {
        !occupied
            .iter()
            .any(|&(on, start, end)| on == lane && start < to - EPSILON && end > from + EPSILON)
    };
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
/// `COMP`) or the drum editor's (`EDIT`), as REAPER files name them.
pub fn names_a_comp_or_edit(name: &str) -> bool {
    let name = name.trim();
    if name.eq_ignore_ascii_case("comp") || name.eq_ignore_ascii_case("edit") {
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
