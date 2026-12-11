//! What the engine asks of whoever makes its effects: a slot's built-in
//! effects (`fts:reverb`, `fts:sampler`, …) and the plug-in host. The
//! engine keeps a slot's node, its chain of one, its unavailable stand-in
//! and its hosted instances; what each built-in *is* comes from the
//! [`BuiltIns`] an app's assembly gives it (`built-in-effects` for Studio
//! and Session). An app given none ([`NoBuiltIns`], Ignition) links no
//! effect DSP and hosts no plug-ins: a slot of a built-in effect is put in
//! the graph passing its sound through, [`Unmade::NotInThisApp`] saying why.
//!
//! Moved out of `studio-engine`'s `effects.rs` as it was: the types, and
//! the registry's questions as a trait.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use parameters::Normalized;
use plugin_host::{InstanceId, PluginError, PluginHostRef};
use processor::Processor;
use project_graph::Takes;
use serde::Serialize;
use time::SampleRate;

/// What makes hosted plug-ins' sound: the host, and its implementation's
/// way to an instance's processor (the service has none: `plugin-host`);
/// and, when the host can, reloading rebuilt bundles.
pub struct Hosting {
    pub host: PluginHostRef,
    #[allow(clippy::type_complexity)]
    pub sound: Box<dyn Fn(InstanceId, f32) -> Result<Box<dyn Processor>, PluginError> + Send + Sync>,
    pub reloading: Option<plugin_host::ReloadingRef>,
}

/// Why a slot's effect couldn't be made.
#[derive(Debug, Clone, PartialEq, Serialize, thiserror::Error)]
#[serde(tag = "unmade", rename_all = "snake_case")]
pub enum Unmade {
    #[error(transparent)]
    NotAnEffectId { error: PluginError },
    #[error("there's no built-in effect {id}")]
    NoSuchBuiltIn { id: String },
    /// A built-in effect, in an app that has none (Ignition).
    #[error("{id} is one of the built-in effects, and this app doesn't have them")]
    NotInThisApp { id: String },
    #[error("no plug-in host is running, so {id} can't be loaded")]
    NoHost { id: String },
    #[error("the host: {error}")]
    Host { error: PluginError },
    #[error("{id} didn't build: {why}")]
    Failed { id: String, why: String },
    /// Making it panicked (the host, or the effect's own code): it's put in
    /// the graph passing its sound through, and the engine carries on.
    #[error("{id} panicked while it was made: {why}")]
    Panicked { id: String, why: String },
}

/// What a slot's effect is in the graph.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum EffectStatus {
    /// Playing: its processor's name and declared latency.
    Ready { name: &'static str, latency: u32 },
    /// Not found or failed: its sound passes through.
    Unavailable { why: Unmade },
}

/// What follows a slot's values into its effect: sets them all, and says
/// the latency the effect wants after them when that can change (a
/// lookahead): the engine has the graph compensate it.
pub type Parameters = Box<dyn Fn(&Values) -> Option<u32> + Send + Sync>;

/// A block's values by key (`signal::Block::params`): the numbered ones
/// are what an engine or a hosted plug-in takes, by place (normalized).
pub type Values = BTreeMap<String, f64>;

/// Frees, on the control side, what the effect's audio side has finished
/// with (replaced chains, ended voices). The engine calls it on its report
/// timer, so memory goes back while nothing is being changed.
pub type Collect = Box<dyn Fn() + Send + Sync>;

/// A slot's effect, made: the processor for the graph, and what follows the
/// slot's parameter values into it.
pub struct Made {
    pub processor: Box<dyn Processor>,
    pub parameters: Parameters,
    /// The most latency the effect can have, for its slot's dry line.
    pub most_latency: u32,
    pub collect: Collect,
    /// The hosted instance, to release when the slot goes.
    pub instance: Option<InstanceId>,
}

/// What the engine makes effects for.
#[derive(Clone, Copy)]
pub struct Making {
    pub rate: SampleRate,
    pub max_frames: u32,
}

/// A block's numbered values as an engine's controller takes them:
/// (number, position).
pub fn slot_values(values: &Values) -> impl Iterator<Item = (u32, Normalized)> + '_ {
    values
        .iter()
        .filter_map(|(key, value)| Some((project_graph::effects::numbered(key)?, Normalized::new(*value))))
}

/// The built-in effects an app has, and its plug-in host: what the
/// engine's registry asks, by a built-in's name (`reverb` for
/// `fts:reverb`). The signal chain (`fts:signal`) and the signal blocks
/// that stand alone are the engine's own, never asked here.
pub trait BuiltIns: Send + Sync {
    /// Every built-in this makes.
    fn names(&self) -> Vec<&'static str>;

    /// Built-in `name`'s parameters, its contract's list (a parameter's
    /// place is its number on the block); `None` for one this doesn't make.
    fn parameters(&self, name: &str) -> Option<Arc<Vec<parameters::Parameter>>>;

    /// What built-in `name` takes in; `None` for one this doesn't make
    /// (another built-in: the host's to describe, if one runs).
    fn takes(&self, name: &str) -> Option<Takes>;

    /// Whether built-in `name` puts out MIDI (a `midi` output, part of its
    /// track's MIDI).
    fn midi_out(&self, name: &str) -> bool;

    /// Whether built-in `name` has a `key` input (a sidechain).
    fn key_in(&self, name: &str) -> bool;

    /// Make built-in `name` for `block`: [`Unmade::NoSuchBuiltIn`] for one
    /// this doesn't make.
    fn make(&self, name: &str, block: &signal::Block, making: Making) -> Result<Made, Unmade>;

    /// A plug-in host over `folders` (the app's `plugin_folders`), if this
    /// app hosts plug-ins.
    fn host(&self, folders: Vec<PathBuf>) -> Option<Hosting>;
}

/// The built-ins an engine is given, shared.
pub type BuiltInsRef = Arc<dyn BuiltIns>;

/// No built-in effects and no plug-in host: an app with no effect DSP.
pub struct NoBuiltIns;

impl BuiltIns for NoBuiltIns {
    fn names(&self) -> Vec<&'static str> {
        Vec::new()
    }
    fn parameters(&self, _: &str) -> Option<Arc<Vec<parameters::Parameter>>> {
        None
    }
    fn takes(&self, _: &str) -> Option<Takes> {
        None
    }
    fn midi_out(&self, _: &str) -> bool {
        false
    }
    fn key_in(&self, _: &str) -> bool {
        false
    }
    fn make(&self, name: &str, _: &signal::Block, _: Making) -> Result<Made, Unmade> {
        Err(Unmade::NotInThisApp { id: format!("fts:{name}") })
    }
    fn host(&self, _: Vec<PathBuf>) -> Option<Hosting> {
        None
    }
}
