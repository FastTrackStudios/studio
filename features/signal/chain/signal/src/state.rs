//! What an instance saves: one blob, the same in every host.
//!
//! A [`SignalState`] is what an instance saves (the CLAP's state chunk, a
//! track's state in Studio's session): its [`Instance`] mode and the
//! [`Chain`] it plays. One chain serves both modes:
//!
//! - **multi-channel**: one instance runs every layer, each fed from its
//!   own input channels and summed into its output channels;
//! - **per-track**: the instance on a track is a port of a shared session
//!   and runs only the layers of its port (`Kick/In`), fed from the
//!   track's own channels. The kit's instances share the chain, its macros
//!   and its hits through the session; the host routes and sums the audio.
//!
//! The blob is JSON (`signal-dsp`'s `state::to_blob` and `from_blob`
//! write and read it); [`SignalState::check_version`] is the rule a read
//! applies. Moved from `signal-dsp` (`state.rs`, and `session.rs`'s
//! `SessionId`, `PortName` and `SessionLink`).

use alloc::string::String;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::chain::Chain;

/// The state format's version. A newer state than this build reads is
/// refused, not guessed at.
pub const STATE_VERSION: u32 = 1;

/// What an instance saves and loads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SignalState {
    pub version: u32,
    #[serde(default)]
    pub instance: Instance,
    /// The chain it plays (stored as `preset`).
    #[serde(rename = "preset")]
    pub chain: Chain,
}

/// How this instance runs the chain.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "kebab-case")]
pub enum Instance {
    /// One instance, every layer: the multi-channel mode.
    #[default]
    MultiChannel,
    /// One port of a session shared by the instances on a kit's tracks.
    Port(SessionLink),
}

/// A session's id, saved in each instance's state. Instances with the same
/// id in one process share one session.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct SessionId(pub String);

/// Which port of the session an instance is: its track's role in the kit
/// (`Kick/In`, `Kick/Sum`, `Snare/Trig`, `Rooms`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PortName(pub String);

/// What an instance in the per-track mode saves: its session, and its port.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionLink {
    pub session: SessionId,
    pub port: PortName,
}

/// Why a state blob was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StateError {
    /// Not a Signal state.
    #[error("not a Signal state: {0}")]
    Parse(String),
    /// Written by a newer Signal than this one.
    #[error("state version {found} is newer than this Signal reads ({supported})")]
    TooNew { found: u32, supported: u32 },
}

impl SignalState {
    /// A multi-channel instance of `chain`.
    #[must_use]
    pub const fn new(chain: Chain) -> Self {
        Self {
            version: STATE_VERSION,
            instance: Instance::MultiChannel,
            chain,
        }
    }

    /// The state, if this build reads its version.
    ///
    /// # Errors
    ///
    /// [`StateError::TooNew`] when a newer Signal wrote it.
    pub fn check_version(self) -> Result<Self, StateError> {
        if self.version > STATE_VERSION {
            return Err(StateError::TooNew {
                found: self.version,
                supported: STATE_VERSION,
            });
        }
        Ok(self)
    }
}
