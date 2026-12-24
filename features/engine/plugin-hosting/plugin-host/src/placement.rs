//! Where a plug-in runs: in the engine's process, or in a process of its
//! own, so one that crashes or hangs can't stop the show. A choice per
//! plug-in, kept by whoever routes instances to the hosts ([`Placing`]),
//! with a default that depends on what the plug-in is for ([`Purpose`]).

use alloc::string::String;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Descriptor, Format, PluginId};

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

/// What a plug-in is hosted for, which decides where it runs by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// A song's mix (Session, Ignition): a crash must not stop the show,
    /// and a block of latency more is never heard.
    Mix,
    /// Signal's live rig: a player hears every millisecond, so it runs in
    /// the engine unless the player chooses the sandbox.
    LiveRig,
}

/// The FTS host extensions (`com.fasttrackstudio.*`) a sandbox forwards to
/// its child: the timeline and its claim (from the engine to the child),
/// the engine's actions (from the child to the engine), and their events
/// (the `timeline` topic, answered in the child). A plug-in that asks for
/// one not listed runs in the engine ([`place`]). They're CLAP's alone:
/// VST3 and Audio Units have nothing like them.
pub const SANDBOX_FORWARDS: &[&str] = &[
    "com.fasttrackstudio.host-timeline/1",
    "com.fasttrackstudio.host-actions/1",
    "com.fasttrackstudio.host-events/1",
];

/// Why a plug-in runs where it does, for the screen that shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "because", rename_all = "snake_case")]
pub enum PlacedBecause {
    /// Nobody chose: [`Placement::default_for`].
    Default,
    /// Someone chose it ([`Placing::set_placement`]).
    Chosen,
    /// It asked for a host extension a sandbox doesn't forward, so it runs
    /// in the engine whatever was chosen.
    NeedsHostExtension { extension: String },
    /// It would run sandboxed, and this app's sandbox can't host it (no
    /// sandbox, or not yet its format): it runs in the engine.
    NoSandbox { why: String },
}

/// Where a plug-in runs, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Placed {
    pub placement: Placement,
    pub because: PlacedBecause,
}

impl Placement {
    /// Where a plug-in of `format` runs until someone chooses: Studio's
    /// own always in the engine; everyone else's in a sandbox in a mix, in
    /// the engine on the live rig.
    #[must_use]
    pub const fn default_for(format: Format, purpose: Purpose) -> Placement {
        match (format, purpose) {
            (Format::BuiltIn, _) | (_, Purpose::LiveRig) => Placement::InProcess,
            (Format::Clap | Format::Vst3 | Format::Vst | Format::Au | Format::Lv2 | Format::Js, Purpose::Mix) => Placement::Sandboxed,
        }
    }
}

/// Where `plugin` runs for `purpose`, given what (if anything) was
/// `chosen`: a host extension the sandbox can't forward keeps it in the
/// engine; then the choice; then the default.
#[must_use]
pub fn place(plugin: &Descriptor, chosen: Option<Placement>, purpose: Purpose) -> Placed {
    if let Some(extension) = unforwarded(&plugin.host_extensions) {
        return Placed {
            placement: Placement::InProcess,
            because: PlacedBecause::NeedsHostExtension {
                extension: extension.into(),
            },
        };
    }
    match chosen {
        Some(placement) if !plugin.id.format.is_built_in() => Placed {
            placement,
            because: PlacedBecause::Chosen,
        },
        Some(_) | None => Placed {
            placement: Placement::default_for(plugin.id.format, purpose),
            because: PlacedBecause::Default,
        },
    }
}

/// The first of `asked` a sandbox doesn't forward.
fn unforwarded(asked: &[String]) -> Option<&str> {
    asked
        .iter()
        .map(String::as_str)
        .find(|extension| !SANDBOX_FORWARDS.contains(extension))
}

/// The per-plug-in choice of where it runs. A new choice applies to
/// instances made after it; running ones stay where they are.
#[architect::service(fake)]
pub trait Placing {
    /// Where `id`'s next instance for `purpose` runs, and why ([`place`]).
    fn placement(&self, id: PluginId, purpose: Purpose) -> Result<Placed, crate::PluginError>;

    /// Run `id`'s next instances `placement`. A built-in can only run in
    /// the engine: a sandbox for it is refused.
    fn set_placement(&self, id: PluginId, placement: Placement) -> Result<(), crate::PluginError>;
}
