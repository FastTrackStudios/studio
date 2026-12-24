//! A plug-in that can't play, as a slot shows it. A slot in trouble is
//! bypassed (its sound passes dry) and the show goes on; its settings are
//! kept, so it plays again as it was once it can.

use alloc::string::String;
use core::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::PluginError;

/// Why a slot's plug-in isn't playing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "trouble", rename_all = "snake_case")]
pub enum Trouble {
    /// It was playing and died (in the engine, a failed block; sandboxed,
    /// its process).
    Crashed { why: String },
    /// It's installed and wouldn't load, activate or start.
    CouldNotStart { why: String },
    /// No plug-in with its id is installed here (another machine's, or
    /// removed). Its slot keeps its state for when it is.
    NotInstalled,
}

impl Trouble {
    /// The trouble a host's refusal to make or start an instance means.
    #[must_use]
    pub fn of(error: &PluginError) -> Trouble {
        match error {
            PluginError::NoSuchPlugin { .. } | PluginError::NotAPluginId { .. } => Trouble::NotInstalled,
            PluginError::Crashed { why } => Trouble::Crashed { why: why.clone() },
            other => Trouble::CouldNotStart {
                why: alloc::string::ToString::to_string(other),
            },
        }
    }
}

/// As the slot shows it: "Crashed: …", "Could not start: …", "Not
/// installed; kept with its settings".
impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Trouble::Crashed { why } => write!(f, "Crashed: {why}"),
            Trouble::CouldNotStart { why } => write!(f, "Could not start: {why}"),
            Trouble::NotInstalled => f.write_str("Not installed; kept with its settings"),
        }
    }
}
