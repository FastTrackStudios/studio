//! Signal: the one system that composes processors into a chain, block →
//! module → layer → the whole chain, saved as presets at each level. A
//! track's effects are a chain; so is a guitar rig, a drum kit, an
//! instrument.
//!
//! - **Values.** [`Block`]: one processor, named by the id `plugin-host`
//!   and `fx-chain` use ([`BlockKind::processor`]), with its settings.
//!   [`Module`]: blocks of a layer that belong together. [`Layer`]: an
//!   ordered path from inputs to outputs or into another layer, with sends,
//!   hit detection and the mix [`Phase`]s. [`Chain`]: every layer and its
//!   [`Macro`]s. [`SignalState`]: what an instance saves (a chain and how
//!   it runs). [`Presets`]: a [`BlockPreset`], [`ModulePreset`],
//!   [`LayerPreset`] or [`ChainPreset`].
//! - **Parameters** are `parameters`' everywhere: a block keeps plain
//!   values by its processor's parameter ids, and a block's parameter on a
//!   chain is a [`parameters::Address`] ([`BlockParameter::address`]).
//! - **Actions.** [`ChainAction`] and [`Chain::apply`]: what anyone can do
//!   to a chain. [`PresetAction`] and [`Presets::apply`]: saving, loading,
//!   renaming and deleting presets. [`SignalError`]: why one was refused.
//!
//! The values moved here from `signal-dsp` (its `state`, and the parts of
//! `block`, `host`, `platform`, `session` and `offline` a state holds); their
//! serialized forms are unchanged, so every saved `SignalState` still
//! loads (`tests/old_data.rs`). `signal-model` keeps the rig library (the
//! catalogues, templates, profiles, songs and setlists, the Loro document
//! and id generation) and turns old rig presets into these.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod action;
mod address;
mod block;
mod chain;
mod delay_times;
mod key;
mod macros;
mod notes;
pub mod offline;
mod patches;
pub mod platform;
mod preset;
mod state;

pub use self::action::{ChainAction, Level, SignalError};
pub use self::address::{BlockParameter, SEPARATOR, parameter_id, parameter_key};
pub use self::block::{AssetRef, Block, BlockKind, Pins, PluginFormat, PluginRef};
pub use self::chain::{BlockPort, Chain, Layer, LayerSend, MAIN, MidiHit, Module, Phase, PhaseTrim, Trigger};
pub use self::delay_times::Since;
pub use self::key::KeySwitch;
pub use self::macros::{BYPASS, Macro, MacroMode, MacroSet, MacroTarget, Middle, Turned, family, reading};
pub use self::notes::{MAX_TRANSPOSE, Notes};
pub use self::patches::{FADE_MS, HEARD_FRAMES, LAST_PATCH, PATCH, Patches, PatchesError, TAIL_SECONDS};
pub use self::preset::{
    BlockPreset, ChainPreset, LayerPreset, ModulePreset, Owner, PresetAction, PresetId, PresetLibrary, PresetLibraryRef, Presets,
};
pub use self::state::{Instance, PortName, STATE_VERSION, SessionId, SessionLink, SignalState, StateError};

#[cfg(test)]
mod tests;
