//! Where a plug-in runs: in the engine's process, or in a process of its
//! own, so one that crashes or hangs can't stop the show. A choice per
//! plug-in, kept by whoever routes instances to the hosts ([`Placing`]).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Format, PluginId};

/// Where a plug-in's instances run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// In the engine: nothing between it and the graph, and a crash in it
    /// is the engine's.
    InProcess,
    /// In a child process: its sound crosses in shared memory, and a block
    /// it's late with, or a crash, leaves its slot passing the sound dry.
    Sandboxed,
}

impl Placement {
    /// Where a plug-in of `format` runs until someone chooses: Studio's
    /// own in the engine, everyone else's in a sandbox.
    #[must_use]
    pub const fn default_for(format: Format) -> Placement {
        match format {
            Format::BuiltIn => Placement::InProcess,
            Format::Clap | Format::Vst3 | Format::Vst | Format::Au | Format::Lv2 | Format::Js => Placement::Sandboxed,
        }
    }
}

/// The per-plug-in choice of where it runs. A new choice applies to
/// instances made after it; running ones stay where they are.
#[architect::service(fake)]
pub trait Placing {
    /// Where `id`'s next instance runs: what was chosen, or
    /// [`Placement::default_for`] its format.
    fn placement(&self, id: PluginId) -> Placement;

    /// Run `id`'s next instances `placement`. A built-in can only run in
    /// the engine: a sandbox for it is refused.
    fn set_placement(&self, id: PluginId, placement: Placement) -> Result<(), crate::PluginError>;
}
