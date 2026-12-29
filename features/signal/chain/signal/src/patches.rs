//! A Signal block's patches: several chains prepared at once, one playing.
//!
//! A track's Signal fx (`fts:signal`) plays one chain, or, when its state
//! is [`Patches`], a set of them: every patch built when the block is made,
//! one playing, a switch between them a live value ([`PATCH`]), never a
//! rebuild. The switch fades the instrument out of one patch and into the
//! other over [`FADE_MS`] (equal power, old Signal's), and the patch left
//! rings on for up to [`TAIL_SECONDS`], so its delays and reverbs aren't
//! cut. A live rig (Signal Live's profile) is a track with such a block.

use alloc::{boxed::Box, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{action::SignalError, chain::Chain};

/// The value that picks the patch playing: the patch's place, from 0.
pub const PATCH: &str = "patch";

/// The highest [`PATCH`] value: a MIDI value's range, so a controller's
/// message can pick a patch; an envelope's 0 to 1 spans 0 to this.
pub const LAST_PATCH: f64 = 127.0;

/// A patch switch's fade: old Signal's.
pub const FADE_MS: f64 = 8.0;

/// The longest a patch left rings on.
pub const TAIL_SECONDS: f64 = 4.0;

/// Several chains on one Signal block: each with its id, in order, and the
/// one that plays when the block is made. Its JSON form (the block's state)
/// is the one Signal Live's sessions saved (`{"patches": [[id, chain]…],
/// "playing": id}`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Patches {
    pub patches: Vec<(String, Chain)>,
    pub playing: String,
}

impl Patches {
    /// Where patch `id` is, if it's here.
    #[must_use]
    pub fn place(&self, id: &str) -> Option<usize> {
        self.patches.iter().position(|(each, _)| each == id)
    }

    /// Where the patch that plays first is: the one named, else the first.
    #[must_use]
    pub fn playing_place(&self) -> usize {
        self.place(&self.playing).unwrap_or(0)
    }

    /// The patch a [`PATCH`] value picks: its place, rounded, held to the
    /// patches there are. `None` when there are none.
    #[must_use]
    pub fn picked(&self, value: f64) -> Option<usize> {
        let last = self.patches.len().checked_sub(1)?;
        let at = if value.is_finite() && value > 0.0 {
            (value + 0.5) as usize
        } else {
            0
        };
        Some(at.min(last))
    }
}

/// Frames of the instrument a patches block keeps for a tuner to read:
/// two periods of a five-string's low B (31 Hz) at 96 kHz.
pub const HEARD_FRAMES: usize = 8192;

/// Why patches couldn't be built, or a patch changed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PatchesError {
    #[error("a block of patches with none")]
    NoPatches,
    #[error("there's no patch {id}")]
    NoPatch { id: String },
    #[error("{patch}: block {block} didn't build: {why}")]
    Unbuilt { patch: String, block: String, why: String },
    #[error("{patch}: block {block} takes no sound")]
    TakesNoSound { patch: String, block: String },
    /// A change the patch's chain can't take.
    #[error("{patch}: {why}")]
    Refused { patch: String, why: Box<SignalError> },
    /// The audio thread hasn't taken the last changes yet: try again.
    #[error("the patches are still taking the last changes")]
    Busy,
}
