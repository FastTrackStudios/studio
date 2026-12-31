//! Set playback: several songs on one output, the next queued while one
//! plays and handed over on the sample the first one ends.
//!
//! The engine doesn't know what a setlist is: it knows a song playing, a
//! song queued after it, and the point it hands over at. Which song is next
//! is the set's (`session`); this is what the engine accepts from it.
//!
//! - [`SetState`]: the song playing ([`Playing`]: which, from where, since
//!   which frame of the engine's clock) and the one queued after it
//!   ([`Queued`]: which, at what point of the current song, and once
//!   scheduled, the frame).
//! - [`SetAction`] and [`SetState::apply`]: play, stop, queue, unqueue, and
//!   when each is refused. [`SetState::tick`]: the engine's clock moving
//!   on: a queued hand-over is **scheduled** once it's within [`LEAD`]
//!   seconds (so the audio thread has it before the moment, and a stop
//!   before then isn't overridden), and **made** once the clock passes its
//!   frame: the next song plays from its start since exactly that frame.
//! - [`Phase`]: those states, named. [`Queued::offset_in`]: where in a
//!   block the hand-over falls, for the audio thread.
//! - [`held`]: which songs of the set are held ready ahead, inside a budget
//!   of memory, and how ready each is.
//! - [`SetPlayback`]: the service.
//!
//! Old Studio: `daw/standalone/src/audio_engine/set_audio.rs`
//! (`schedule_handoff`: both transports locate on one frame of the sync
//! clock) and `studio-engine/src/studio_engine/live.rs` (the roll-on: `LEAD`,
//! scheduled just before the end, called off by a stop, nothing from a song
//! already past its end), at `6985ad98f`. Here the moment is a frame of the
//! engine's clock rather than microseconds of a sync clock, so it's exact.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::Block;

pub mod held;

pub use held::{Need, Prepared, PreparedSong, SetPrepared};

/// How long before the hand-over point it's scheduled, in seconds (old
/// `live.rs`'s `LEAD`).
pub const LEAD: f64 = 0.5;

/// A song of the set, by the id the set gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct SongId(pub u64);

/// The song playing: from `from` seconds of its timeline, since frame
/// `since` of the engine's clock, `speed` seconds of it a second.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Playing {
    pub song: SongId,
    pub from: f64,
    pub since: u64,
    /// 1 is as it was made.
    #[serde(default = "as_made")]
    pub speed: f64,
}

const fn as_made() -> f64 {
    1.0
}

impl Playing {
    /// Where its playhead is at frame `now`, in seconds.
    pub fn at(&self, now: u64, rate: u32) -> f64 {
        self.from + now.saturating_sub(self.since) as f64 / f64::from(rate) * self.speed
    }

    /// The frame of the engine's clock its playhead reaches `seconds` on:
    /// the nearest, never before `since`.
    pub fn frame_of(&self, seconds: f64, rate: u32) -> u64 {
        let frames = (seconds - self.from) / self.speed.max(f64::EPSILON) * f64::from(rate);
        // `+ 0.5` then truncating rounds a non-negative number to the nearest.
        self.since + (frames.max(0.0) + 0.5) as u64
    }
}

/// The song queued after the one playing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Queued {
    pub song: SongId,
    /// Where in the current song it takes over, in seconds: its end.
    pub at: f64,
    /// The frame of the engine's clock it takes over on, once scheduled.
    #[serde(default)]
    pub frame: Option<u64>,
}

impl Queued {
    /// Where the hand-over falls inside `block`, if it's scheduled there:
    /// the frame the current song stops on and the next starts on.
    pub fn offset_in(&self, block: &Block) -> Option<u32> {
        block.offset_of(self.frame?)
    }
}

/// What set playback is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Stopped,
    Playing,
    /// A song is queued; its hand-over isn't scheduled yet.
    Queued,
    /// The hand-over is on a frame, handed to the audio thread.
    Scheduled,
}

/// Set playback, as values: Room state the engine holds for the set.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct SetState {
    #[serde(default)]
    pub playing: Option<Playing>,
    #[serde(default)]
    pub queued: Option<Queued>,
}

/// What the set can ask of the engine.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SetAction {
    /// Play `song` from `from` seconds, now.
    PlaySong {
        song: SongId,
        #[serde(default)]
        from: f64,
    },
    /// Stop. A hand-over not yet made is called off.
    StopSong,
    /// Play `song` from its start when the playing song reaches `at`
    /// seconds (its end), on that very frame. Replaces anything queued.
    QueueSong { song: SongId, at: f64 },
    /// Call off what's queued.
    Unqueue,
    /// Hold `song` ready, wherever the set stands: before those only next
    /// in line. Refused when the budget hasn't the room.
    PrepareSong { song: SongId },
    /// Let go of `song`, made ready: it's loaded again when it's gone to.
    ReleaseSong { song: SongId },
    /// The most memory the songs held ready may take, bytes; none is half
    /// of this machine's.
    SetMemoryBudget {
        #[serde(default)]
        bytes: Option<u64>,
    },
}

/// Why a set action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum SetError {
    #[error("a song is already playing: stop it, or queue the next")]
    AlreadyPlaying,
    #[error("no song is playing")]
    NotPlaying,
    #[error("nothing is queued")]
    NothingQueued,
    #[error("the song is at {playhead} s, past {at} s")]
    PointPassed { playhead: f64, at: f64 },
    #[error("{seconds} isn't a place in a song")]
    NotATime { seconds: f64 },
    #[error("the hand-over is scheduled for frame {frame}: it can't change now")]
    Scheduled { frame: u64 },
    /// Not the rule's: the engine's. The set open has no song by that id
    /// it can load here (a section, a song not here, no such entry).
    #[error("song {} can't be loaded here", song.0)]
    NotHere { song: SongId },
    #[error("that takes {} MB of memory, and the songs may take {} MB", needs.div_ceil(1 << 20), has >> 20)]
    OverBudget { needs: u64, has: u64 },
    #[error("song {} isn't made ready", song.0)]
    NotPrepared { song: SongId },
    #[error("song {} is the one open: go to another first", song.0)]
    StillSounding { song: SongId },
}

fn check_time(seconds: f64) -> Result<f64, SetError> {
    if seconds.is_finite() && seconds >= 0.0 {
        Ok(seconds)
    } else {
        Err(SetError::NotATime { seconds })
    }
}

impl SetState {
    pub fn phase(&self) -> Phase {
        match (self.playing, self.queued) {
            (None, _) => Phase::Stopped,
            (Some(_), None) => Phase::Playing,
            (Some(_), Some(Queued { frame: None, .. })) => Phase::Queued,
            (Some(_), Some(Queued { frame: Some(_), .. })) => Phase::Scheduled,
        }
    }

    /// The state after `action` at frame `now` of a clock running at
    /// `rate`, or why it's refused: playing over a song (stop first),
    /// stopping or queueing with nothing playing, a point the song has
    /// passed, a time that isn't one, unqueueing nothing, or changing a
    /// hand-over already scheduled (the audio thread has it).
    pub fn apply(&self, action: &SetAction, now: u64, rate: u32) -> Result<SetState, SetError> {
        match *action {
            SetAction::PlaySong { song, from } => {
                if self.playing.is_some() {
                    return Err(SetError::AlreadyPlaying);
                }
                Ok(SetState {
                    playing: Some(Playing {
                        song,
                        from: check_time(from)?,
                        since: now,
                        speed: 1.0,
                    }),
                    queued: None,
                })
            }
            SetAction::StopSong => {
                self.playing.ok_or(SetError::NotPlaying)?;
                Ok(SetState::default())
            }
            SetAction::QueueSong { song, at } => {
                let playing = self.playing.ok_or(SetError::NotPlaying)?;
                self.unscheduled()?;
                let at = check_time(at)?;
                let playhead = playing.at(now, rate);
                if at < playhead {
                    return Err(SetError::PointPassed { playhead, at });
                }
                let queued = Queued { song, at, frame: None };
                Ok(SetState {
                    queued: Some(queued),
                    ..*self
                }
                .tick(now, rate))
            }
            SetAction::Unqueue => {
                self.queued.ok_or(SetError::NothingQueued)?;
                self.unscheduled()?;
                Ok(SetState { queued: None, ..*self })
            }
            // What's held ready changes nothing that plays ([`held`]).
            SetAction::PrepareSong { .. } | SetAction::ReleaseSong { .. } | SetAction::SetMemoryBudget { .. } => Ok(*self),
        }
    }

    fn unscheduled(&self) -> Result<(), SetError> {
        match self.queued.and_then(|queued| queued.frame) {
            Some(frame) => Err(SetError::Scheduled { frame }),
            None => Ok(()),
        }
    }

    /// The state once the engine's clock is at `now`: a queued hand-over
    /// within [`LEAD`] of its point is scheduled on its frame; one whose
    /// frame has come is made, the next song playing from its start since
    /// that frame (not since `now`: it started on the sample).
    pub fn tick(&self, now: u64, rate: u32) -> SetState {
        let (Some(playing), Some(mut queued)) = (self.playing, self.queued) else {
            return *self;
        };
        if queued.frame.is_none() && queued.at - playing.at(now, rate) <= LEAD {
            queued.frame = Some(playing.frame_of(queued.at, rate));
        }
        match queued.frame {
            Some(frame) if now >= frame => SetState {
                playing: Some(Playing {
                    song: queued.song,
                    from: 0.0,
                    since: frame,
                    speed: 1.0,
                }),
                queued: None,
            },
            Some(_) | None => SetState {
                queued: Some(queued),
                ..*self
            },
        }
    }
}

/// Set playback, as the engine offers it to the set. Its clock is the
/// engine's, in frames; it moves on its own, and every answer is as of
/// now.
#[architect::service(fake)]
pub trait SetPlayback {
    /// Run an action, by [`SetState::apply`]'s rule.
    #[traced(name = "set action", record(action))]
    fn execute(&self, action: SetAction) -> Result<(), SetError>;

    /// The state now, every hand-over that has come made.
    #[traced(skip)]
    fn state(&self) -> SetState;

    /// The engine's clock, in frames.
    #[traced(skip)]
    fn now(&self) -> u64;

    /// How ready each song of the set open is, and the budget they're held
    /// in; nothing with no set open.
    #[traced(skip)]
    fn prepared(&self) -> SetPrepared;
}

/// The JSON Schema of [`SetAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(SetAction)
}

#[cfg(test)]
mod tests;
