//! Recording a whole show: every input, and what the house hears, in files
//! that go on from the first song to the last, whatever song is open.
//!
//! - [`ShowRecordingSettings`]: what is recorded, kept by this device.
//! - [`ShowRecordingAction`] and its rule, [`ShowRecordingSettings::apply`].
//! - [`Show`]: a recording written down beside its files: a [`Piece`] for
//!   each stretch the sound card was there, each with a file a source. The
//!   show has frames of its own, from 0 at its start, counted on through a
//!   sound card that went: [`Show::frame_of`] finds one by the engine's
//!   clock, which is how the show log says when things happened.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The file a [`Show`] is kept in, in its recording's folder.
pub const SHOW_FILE: &str = "show.json";
/// The name of the folder all of them are in, beside the setlists.
pub const FOLDER: &str = "Show Recordings";
/// Less than this left on the disk, minutes, and a recording isn't begun.
pub const LEAST_MINUTES: u64 = 10;

/// Something played, recorded as it goes out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "print", rename_all = "snake_case")]
pub enum Print {
    /// The main outputs: before this room's own level, dim and mono.
    House,
    /// The sound card's outputs from `first` (0 is its first), `count` of
    /// them: what goes to somebody's ears.
    Outputs { first: u16, count: u16 },
}

/// What a show recording takes, on this device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ShowRecordingSettings {
    /// Begun as show mode is entered, and ended as it's left.
    pub with_show: bool,
    /// The sound card's inputs, from 0. None: every one it has.
    pub inputs: Option<Vec<u16>>,
    pub prints: Vec<Print>,
}

impl Default for ShowRecordingSettings {
    fn default() -> Self {
        ShowRecordingSettings {
            with_show: false,
            inputs: None,
            prints: Vec::from([Print::House]),
        }
    }
}

/// What anyone can do about it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ShowRecordingAction {
    /// Record from now on, in a new folder in `folder`, or in
    /// `Show Recordings` beside the setlists. The show is logged with it.
    StartShowRecording {
        #[serde(default)]
        folder: Option<String>,
    },
    /// End it: every file whole.
    StopShowRecording,
    /// Record these inputs of the sound card (from 0), or with none said
    /// every one it has. One going on keeps those it began with.
    SetInputs {
        #[serde(default)]
        inputs: Option<Vec<u16>>,
    },
    /// Record these of what is played, too. One going on keeps those it
    /// began with.
    SetPrints { prints: Vec<Print> },
    /// Whether show mode begins and ends one.
    SetWithShow { on: bool },
    /// Mark what is heard now: in the show's log, and in the song open
    /// unless the show has it locked.
    DropMarker {
        #[serde(default)]
        name: Option<String>,
        /// `0xRRGGBB`, or the ruler's own.
        #[serde(default)]
        color: Option<u32>,
    },
}

/// Why not.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ShowRecordingError {
    #[error("the show is being recorded already, in {folder}")]
    AlreadyRolling { folder: String },
    #[error("no show is being recorded")]
    NotRolling,
    #[error("there's nothing to record: the sound card has no inputs, or none is chosen, and nothing played is either")]
    NoInputs,
    #[error("the disk has room for {minutes} more minutes of this: free some, or record less")]
    DiskTooFull { minutes: u64 },
    #[error("there's nowhere to keep it: open a set first, or say a folder")]
    NoFolder,
    #[error("nothing is playing to mark, and no show is being recorded")]
    NothingPlaying,
    #[error("{path}: {why}")]
    File { path: String, why: String },
}

/// What the engine is to do for an action, once the rule lets it.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Start { folder: Option<String> },
    Stop,
    Keep(ShowRecordingSettings),
    Mark { name: Option<String>, color: Option<u32> },
}

/// What goes on as an action is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Context<'a> {
    /// The folder of the recording going on.
    pub rolling: Option<&'a str>,
    pub playing: bool,
    /// The sound card's inputs.
    pub inputs: u16,
    /// How long the disk lasts for these settings; none when it can't be told.
    pub minutes_left: Option<u64>,
}

impl ShowRecordingSettings {
    /// The inputs recorded, of a sound card's `there`.
    pub fn inputs_of(&self, there: u16) -> Vec<u16> {
        match &self.inputs {
            None => (0..there).collect(),
            Some(chosen) => {
                let mut chosen: Vec<u16> = chosen.iter().copied().filter(|input| *input < there).collect();
                chosen.sort_unstable();
                chosen.dedup();
                chosen
            }
        }
    }

    /// How many channels are written, with `inputs` on the sound card.
    pub fn channels(&self, inputs: u16) -> u64 {
        let prints = self.prints.iter().map(|print| match print {
            Print::House => 2,
            Print::Outputs { count, .. } => u64::from(*count),
        });
        self.inputs_of(inputs).len() as u64 + prints.sum::<u64>()
    }

    /// What `action` comes to.
    ///
    /// # Errors
    /// It isn't done now: why.
    pub fn apply(&self, action: &ShowRecordingAction, now: Context<'_>) -> Result<Step, ShowRecordingError> {
        let with = |change: &dyn Fn(&mut ShowRecordingSettings)| {
            let mut next = self.clone();
            change(&mut next);
            Ok(Step::Keep(next))
        };
        match action {
            ShowRecordingAction::StartShowRecording { folder } => {
                if let Some(folder) = now.rolling {
                    return Err(ShowRecordingError::AlreadyRolling { folder: folder.into() });
                }
                if self.channels(now.inputs) == 0 {
                    return Err(ShowRecordingError::NoInputs);
                }
                if let Some(minutes) = now.minutes_left.filter(|minutes| *minutes < LEAST_MINUTES) {
                    return Err(ShowRecordingError::DiskTooFull { minutes });
                }
                Ok(Step::Start { folder: folder.clone() })
            }
            ShowRecordingAction::StopShowRecording => now.rolling.map(|_| Step::Stop).ok_or(ShowRecordingError::NotRolling),
            ShowRecordingAction::SetInputs { inputs } => with(&|next| next.inputs.clone_from(inputs)),
            ShowRecordingAction::SetPrints { prints } => with(&|next| next.prints.clone_from(prints)),
            ShowRecordingAction::SetWithShow { on } => with(&|next| next.with_show = *on),
            ShowRecordingAction::DropMarker { name, color } => {
                if !now.playing && now.rolling.is_none() {
                    return Err(ShowRecordingError::NothingPlaying);
                }
                Ok(Step::Mark {
                    name: name.clone().filter(|name| !name.trim().is_empty()),
                    color: *color,
                })
            }
        }
    }
}

/// What a file is of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum Source {
    /// The sound card's input, from 0.
    Input { channel: u16 },
    Print(Print),
}

/// One file of a piece.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Recorded {
    /// Its name in the recording's folder.
    pub file: String,
    /// What it's of, as people call it: the same in every piece.
    pub name: String,
    pub of: Source,
}

/// A stretch of the show recorded without the sound card going: a file for
/// each source, all as long.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Piece {
    /// The show's frame of its first.
    pub at: u64,
    /// The engine's clock at its first; none before a frame came.
    pub clock: Option<u64>,
    /// How many there are; none while it's written, or when it never ended.
    pub frames: Option<u64>,
    /// Silence in it for sound the disk was too slow for: from which of its
    /// frames, how many.
    #[serde(default)]
    pub gaps: Vec<(u64, u64)>,
    pub files: Vec<Recorded>,
}

/// A show recording: what's in its folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Show {
    pub set: String,
    /// When it began, milliseconds since 1970, UTC.
    pub began: i64,
    /// Its frames a second.
    pub rate: u32,
    /// The show's log: its whole path.
    #[serde(default)]
    pub log: Option<String>,
    pub pieces: Vec<Piece>,
}

impl Show {
    /// The show's frame at `clock` of the engine's. While the sound card was
    /// gone, the last before; before the show, its first. None for a show
    /// nothing came of.
    pub fn frame_of(&self, clock: u64) -> Option<u64> {
        let mut found = None;
        for piece in &self.pieces {
            let Some(first) = piece.clock else { continue };
            if clock < first {
                return found.or(Some(piece.at));
            }
            let into = piece.frames.map_or(clock - first, |frames| frames.min(clock - first));
            found = Some(piece.at + into);
        }
        found
    }

    /// How long it is, in its frames, as far as is written down.
    pub fn frames(&self) -> u64 {
        self.pieces
            .last()
            .map_or(0, |piece| piece.at + piece.frames.unwrap_or(0))
    }

    /// Whether the program ended before the recording did.
    pub fn cut_short(&self) -> bool {
        self.pieces.iter().any(|piece| piece.frames.is_none())
    }
}

/// The recording going on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Rolling {
    pub folder: String,
    pub began: i64,
    /// How long it is by now.
    pub seconds: u64,
    /// How many channels are written.
    pub channels: u64,
    /// The sound card is gone: it goes on when it's back.
    pub waits: bool,
    /// Frames there was no time to write.
    pub dropped: u64,
}

/// Everything about it, for a screen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ShowRecordingNow {
    pub settings: ShowRecordingSettings,
    pub rolling: Option<Rolling>,
    /// How long the disk lasts for these settings; none when it can't be told.
    pub minutes_left: Option<u64>,
    /// Why the last one ended before it was told to.
    pub trouble: Option<String>,
    /// The last one's folder.
    pub last: Option<String>,
}

#[cfg(test)]
mod tests;
