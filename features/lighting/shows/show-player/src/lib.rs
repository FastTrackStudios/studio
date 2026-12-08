//! The cue player as a processor, the contract half (beside `show`, so
//! the show's values don't depend on the engine's foundations): its ports, what it's
//! told, what it reports, how it follows the transport, and where its DMX
//! frames fall in a block.
//!
//! In old Studio the show played inside the 3D stage's render loop
//! (`ignition-viz` `tick_playback`, `show.rs` `apply_output`): DMX was
//! quantised to the render frame and a slow GPU frame delayed a cue. Here
//! it's a `processor::Processor` on the engine's audio thread: it reads
//! the block's time, ticks the show and writes `dmx` events at the frames
//! [`frames_in`] says, so a cue lands on the DMX frame that contains its
//! downbeat at any block size.
//!
//! Like every player in the graph it takes the transport's `timeline`
//! (`transport::Timeline`) on its first input, so it stops with the
//! transport and follows seeks and loops; its frames are counted on the
//! timeline ([`frames_in_run`]) while it follows the transport.
//!
//! The implementation is `show-engine`: the show is cooked on the control
//! side by the cue engine (`light-show`, `light-playback`) and `dmx-encode`
//! (`show-cook`), and the processor plays what's cooked.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use processor::Port;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::Block;

use show::{Class, CueId, CueListId};

/// The processor's name, for the graph and its meter.
pub const NAME: &str = "cue-player";

/// Its ports: the transport's timeline (where each frame of the block is
/// on the timeline, and whether it's playing), the sound it listens to
/// (band levels for sound-reactive recipes and `Trig::Sound`,
/// `r[playback.sound-in]`; not fed by the graph yet) and the DMX it plays.
pub const PORTS: &[Port] = &[
    Port::input::<transport::Timeline>(TIMELINE),
    Port::input::<audio::Audio>(SOUND),
    Port::output::<dmx::Dmx>(DMX),
];
/// The timeline input's name: the same as every player's, so the graph
/// connects the transport to it (`project-graph`).
pub const TIMELINE: &str = "timeline";
/// The input port's name.
pub const SOUND: &str = "sound";
/// The output port's name.
pub const DMX: &str = "dmx";

/// How many DMX frames a second the player makes, unless told otherwise:
/// the old sender's rate (`dmx-artnet`, `max_hz`), and what DMX512 carries
/// at a full universe (about 44 Hz).
pub const DEFAULT_RATE_HZ: u32 = 40;

/// How the player moves through a cue list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Follow {
    /// By the transport: each cue with a position (`at`, or a `Trig::At`)
    /// is taken when the playhead reaches it, through the project's tempo
    /// map; a jump of the playhead **seeks** (the state at bar 43 is the
    /// state as if played to bar 43; nothing fires on the way). While the
    /// transport is stopped, GO still steps.
    #[default]
    Transport,
    /// By hand only: GO, back, go to.
    Manual,
}

/// Something the player is told to do, once, in order (a `#[command]`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum PlayerCommand {
    /// Play this list (a song's), from its first cue.
    Load {
        list: CueListId,
    },
    /// Take the next cue by hand, on wall time, over the timeline's (the
    /// `show` contract's "hand and timeline"); the first GO starts a hand
    /// take from the cue the timeline is on.
    Go,
    /// Go back to the previous cue.
    Back,
    /// Take this cue now.
    GoTo {
        cue: CueId,
    },
    /// Hold the fades where they are.
    Pause,
    Resume,
    /// Let go of the hand take, so the timeline shows again; with no hand
    /// take, let go of the list.
    Release,
    /// A playback class's master, 0 to 1 (it scales dimmers).
    SetMaster {
        class: Class,
        level: f32,
    },
    SetFollow {
        follow: Follow,
    },
    /// DMX frames a second, 1 to 44.
    SetRate {
        hz: u32,
    },
}

/// What the player reports after each block (a `#[state]`): subscribers
/// are woken on every change.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlayerState {
    pub list: Option<CueListId>,
    /// The cue last taken.
    pub current: Option<CueId>,
    /// The cue GO takes.
    pub next: Option<CueId>,
    /// How far the newest fade has come, 0 to 1.
    pub fade: f32,
    pub paused: bool,
    pub follow: Follow,
    pub rate_hz: u32,
}

impl Default for PlayerState {
    fn default() -> PlayerState {
        PlayerState {
            list: None,
            current: None,
            next: None,
            fade: 1.0,
            paused: false,
            follow: Follow::Transport,
            rate_hz: DEFAULT_RATE_HZ,
        }
    }
}

/// Why a player command was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum PlayerError {
    #[error("a DMX rate is 1 to 44 frames a second, not {hz}")]
    BadRate { hz: u32 },
    #[error("a master is 0 to 1, not {level}")]
    BadLevel { level: f32 },
}

impl PlayerCommand {
    /// Whether the command can be sent at all (the show decides whether
    /// the list or cue is there, when it's taken).
    pub fn check(&self) -> Result<(), PlayerError> {
        match *self {
            PlayerCommand::SetRate { hz } if !(1..=44).contains(&hz) => Err(PlayerError::BadRate { hz }),
            PlayerCommand::SetMaster { level, .. } if !(0.0..=1.0).contains(&level) => Err(PlayerError::BadLevel { level }),
            _ => Ok(()),
        }
    }
}

/// One DMX frame inside a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DmxFrame {
    /// Which frame, counted from the clock's 0.
    pub index: u64,
    /// Where in the block it's written: the frame its span starts on.
    pub offset: u32,
    /// The clock frame whose state it carries: the **last** of its span,
    /// so a cue whose time falls anywhere in the span is in this frame
    /// and not in the one before.
    pub shows: u64,
}

/// The engine frame DMX frame `index` starts on at `dmx_hz`: the first
/// whose time is at or after `index / dmx_hz` seconds.
#[must_use]
pub fn frame_start(index: u64, rate: u32, dmx_hz: u32) -> u64 {
    let (rate, hz) = (u128::from(rate), u128::from(dmx_hz.max(1)));
    let start = (u128::from(index) * rate).div_ceil(hz);
    u64::try_from(start).unwrap_or(u64::MAX)
}

/// The DMX frames that start inside a run of `frames` frames whose first
/// sits at timeline sample `position`, counted on the timeline: frame `k`
/// starts on timeline sample [`frame_start`]`(k)`, so a cue at a timeline
/// position is in the frame whose span holds it wherever the transport
/// started. `offset` is where in the run each starts. No allocation. A
/// position before the start has no frames.
pub fn frames_in_run(position: i64, frames: u32, rate: u32, dmx_hz: u32) -> impl Iterator<Item = DmxFrame> {
    let start = u64::try_from(position).unwrap_or(0);
    let skip = u64::try_from(position.saturating_neg().max(0)).unwrap_or(0);
    let frames = u32::try_from(u64::from(frames).saturating_sub(skip)).unwrap_or(0);
    frames_between(start, frames, rate, dmx_hz).map(move |frame| DmxFrame {
        offset: frame.offset + u32::try_from(skip).unwrap_or(0),
        ..frame
    })
}

/// The DMX frames that start inside `block`, in order. No allocation.
pub fn frames_in(block: &Block, dmx_hz: u32) -> impl Iterator<Item = DmxFrame> + use<> {
    frames_between(block.start, block.frames, block.rate.hz(), dmx_hz)
}

/// The DMX frames that start in `frames` frames from clock position `start`.
fn frames_between(start: u64, frames: u32, rate: u32, dmx_hz: u32) -> impl Iterator<Item = DmxFrame> {
    let hz = dmx_hz.max(1);
    let end = start + u64::from(frames);
    // The first frame whose start is at or after the block's.
    let first = (u128::from(start) * u128::from(hz)).div_ceil(u128::from(rate.max(1)));
    let first = u64::try_from(first).unwrap_or(u64::MAX);
    (first..)
        .map(move |index| (index, frame_start(index, rate, hz)))
        .take_while(move |(_, at)| *at < end)
        .map(move |(index, at)| DmxFrame {
            index,
            offset: u32::try_from(at - start).unwrap_or(u32::MAX),
            shows: frame_start(index + 1, rate, hz).saturating_sub(1),
        })
}

#[cfg(test)]
mod tests;
