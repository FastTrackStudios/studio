//! A track's whole timeline, as a plug-in may read it ahead of the
//! playhead: its notes, its controllers and the tempo map, in project
//! quarter notes from project time zero. What CLAP's
//! `com.fasttrackstudio.host-timeline/1` carries (`clap-extensions`,
//! `docs/host-timeline.md`); VST3 and Audio Units have nothing like it.
//!
//! The engine gives each hosted instance its track's ([`TimelineFeed`]) and
//! asks whether the plug-in has claimed its playback: while it has, the
//! track's own notes and controllers aren't sent to it as events (it plays
//! them from the timeline, each ahead by its own lead).

use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{InstanceId, PluginError};

/// One note, as the song plays it.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct TimelineNote {
    pub start_qn: f64,
    pub end_qn: f64,
    /// 0 to 15.
    pub channel: u8,
    pub key: u8,
    /// 1 to 127.
    pub velocity: u8,
    /// 64 when the source has none.
    pub release_velocity: u8,
    /// Stable while the note is kept: the same note, edited, keeps it (its
    /// item, its own id in the item, and the lap of a looped item). `None`:
    /// the source has none.
    #[serde(default)]
    pub id: Option<i32>,
    /// Its typed articulation (`staccato`, `legato`…), an index into
    /// [`TrackTimeline::articulations`]: what the note's notation says,
    /// beside the MIDI that selects it (`timeline-notes.draft/2`).
    #[serde(default)]
    pub articulation: Option<u16>,
}

/// What a note expression changes: CLAP's note expressions, in their order
/// (`CLAP_NOTE_EXPRESSION_*`), with their units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExpressionKind {
    /// Linear gain, 0 to 4.
    Volume,
    /// 0 (left) to 1 (right).
    Pan,
    /// Semitones, −120 to 120.
    Tuning,
    /// 0 to 1.
    Vibrato,
    /// 0 to 1.
    Expression,
    /// 0 to 1.
    Brightness,
    /// 0 to 1.
    Pressure,
}

/// One note's expression at `qn`: `note` is its index in
/// [`TrackTimeline::notes`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TimelineExpression {
    pub qn: f64,
    pub note: u32,
    pub kind: ExpressionKind,
    pub value: f64,
}

/// A stretch the song will be played over (a region of the song).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TimelineRegion {
    pub start_qn: f64,
    pub end_qn: f64,
}

/// What a controller event is, with its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "control", rename_all = "snake_case")]
pub enum Control {
    Cc {
        controller: u8,
        value: u8,
    },
    /// 0 to 16383, 8192 the centre.
    PitchBend {
        value: u16,
    },
    ChannelPressure {
        value: u8,
    },
    PolyPressure {
        key: u8,
        value: u8,
    },
    Program {
        program: u8,
    },
}

/// A controller event on `channel` at `qn`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TimelineControl {
    pub qn: f64,
    pub channel: u8,
    pub control: Control,
}

/// One point of the tempo map: `seconds` is where the host's own time has
/// `qn`, so a reader never integrates the map.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TempoPoint {
    pub qn: f64,
    pub seconds: f64,
    pub bpm: f64,
    pub numerator: u16,
    pub denominator: u16,
    /// The tempo ramps (linearly in quarter notes) to the next point;
    /// otherwise it steps there.
    pub ramp: bool,
}

/// A track's timeline: everything a plug-in needs to play its part of the
/// whole song ahead of the playhead.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct TrackTimeline {
    /// Where its content ends (its last item's end).
    pub end_qn: f64,
    /// By `start_qn`.
    pub notes: Vec<TimelineNote>,
    /// By `qn`.
    pub controls: Vec<TimelineControl>,
    /// By `qn`, the first at 0 (none: 120 bpm, 4/4).
    pub tempo: Vec<TempoPoint>,
    /// The notes' expressions, by `qn`.
    #[serde(default)]
    pub expressions: Vec<TimelineExpression>,
    /// The articulations the notes name ([`TimelineNote::articulation`]).
    #[serde(default)]
    pub articulations: Vec<alloc::string::String>,
    /// The loop the transport plays round, while it does: `(start, end)`.
    #[serde(default)]
    pub loop_qn: Option<(f64, f64)>,
    /// The song's regions, by start.
    #[serde(default)]
    pub regions: Vec<TimelineRegion>,
}

/// A host that gives its instances their track's timeline. Only CLAP's has
/// a way to tell a plug-in; a host whose format has none answers
/// `Ok(())` and `Ok(false)` (nothing to give, nothing claimed).
#[architect::service(fake)]
pub trait TimelineFeed {
    /// `instance`'s track's timeline now (`None`: it has no track, or the
    /// track no notes). A timeline other than the last moves its revision.
    fn set_timeline(&self, instance: InstanceId, timeline: Option<TrackTimeline>) -> Result<(), PluginError>;

    /// Whether `instance`'s plug-in has claimed its timeline's playback.
    fn playback_claimed(&self, instance: InstanceId) -> Result<bool, PluginError>;
}
