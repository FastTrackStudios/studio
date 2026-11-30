//! The sampler's hosting half, moved from today's `sampler` as it was: the
//! bank (instruments by MIDI channel, presets, the drum mixer, per-preset FX
//! chains), sampler blocks, engine, module and preset specs, the runtime that
//! renders them, the NAM and cabinet-IR FX, loudness calibration, and
//! document mode (an offline look-ahead render, its real-time player and
//! scheduler).
//!
//! The voice engine is `sampler-dsp`; sample files are `sample-stream`; a
//! plug-in FX slot is `plugin-instance`. [`SamplerRig`] is the
//! control side's rig, offline; what drove it on the old engine
//! (`daw::standalone`) is replaced by `sampler-engine`, a
//! `processor::Processor` that owns a bank ([`SamplerRig::take_bank`]).

// Moved as it was. The old workspace denied clippy pedantic and nursery, so
// its `#[expect]`s for those lints have nothing to meet here.
#![allow(unfulfilled_lint_expectations)]

pub mod assets;
pub mod bank;
pub mod block;
pub mod convolver;
pub mod document;
pub mod document_player;
pub mod document_rt;
pub mod engine_spec;
pub mod loudness;
pub mod mixer;
pub mod module_spec;
pub mod nam;
#[cfg(not(target_arch = "wasm32"))]
pub mod nam_calibrate;
pub mod preset_spec;
pub mod runtime;
pub mod sampler_rig;

pub use crate::bank::{PreloadProfile, SamplerBank};
pub use crate::block::{BlockParams, BlockSpec, SamplerBlock};
pub use crate::convolver::Convolver;
pub use crate::document::{
    DocCc, DocEvent, DocNote, DocumentBusRenderResult, DocumentRenderOptions, DocumentRenderResult, Schedule, ScheduledEvent,
    TempoPoint, TrackDocument, annotate, line_for_chan,
};
pub use crate::document_player::{DocumentPlayer, Input, LiveEvent, Played, SeekPolicy};
pub use crate::document_rt::{BlockTransport, RealtimeScheduler, Reconstructed, reconstruct_at};
pub use crate::engine_spec::{BlockRef, EngineLayerSpec, EngineSpec, FxChainSlot, PortSpec};
pub use crate::mixer::{FxBackend, FxSlotStrip};
pub use crate::module_spec::{ModulePort, ModuleSpec};
pub use crate::nam::NamProcessor;
pub use crate::preset_spec::{
    MacroDef, MacroTarget, MasterFxSlot, NoteRoute, PresetEngineRef, PresetModuleRef, PresetSpec, RoutingRule,
};
pub use crate::sampler_rig::SamplerRig;
pub use crate::runtime::{BufferRef, EngineInstance, LayerRuntime, ModuleInstance, PortRuntime, PresetRuntime, ResolvedEdge};
