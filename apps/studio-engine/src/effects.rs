//! Which processor an effect node runs: the assembly's registry. An
//! effect node is a block of a project chain, or a whole chain as a
//! `fts:signal` block (`project_graph::effects`); its processor
//! (`signal::BlockKind::processor`) is a `plugin_host::PluginId`: `fts:`
//! ids are Studio's own, made here; every other format goes to the plug-in host,
//! which describes it, makes an instance, and (its implementation, not its
//! service) gives the instance's sound. Whatever can't be made is put in the
//! graph as [`effect_slot::Unavailable`], its sound passing through, and
//! reported as [`EffectStatus::Unavailable`] with why: never dropped
//! silently, never a panic.
//!
//! Studio's own (an `fts:` id not listed here goes to the host, which may
//! serve built-ins of its own):
//!
//! | id | what | takes |
//! |---|---|---|
//! | `fts:reverb` | `reverb-engine` | sound |
//! | `fts:delay` | `delay-engine` | sound |
//! | `fts:eq` | `eq-engine` (one stage of the FTS EQ) | sound |
//! | `fts:comp`, `fts:gate`, `fts:limiter` | `comp-engine`, `gate-engine` (Classic or Drum, keyed by a send into its track's channels 3/4), `limiter-engine` | sound |
//! | `fts:saturation` | `saturation-engine` (the profiled saturator) | sound |
//! | `fts:modulation` | `modulation-engine` (chorus, flanger, vibrato, tremolo, wah) | sound |
//! | `fts:pitch` | `pitch-engine` (PSOLA, WSOLA, granular, spectral); latency the longest engine's | sound |
//! | `fts:unison` | `unison-engine`: two to eight detuned, spread, delayed voices around the dry centre (FTS Unison), late by its engine | sound |
//! | `fts:transient` | `transient-engine` | sound |
//! | `fts:mic-modeling` | `mic-modeling-engine`; its models from `$FTS_MIC_MODELS` (else `fts/mic-models` under the data folder), unavailable without them | sound |
//! | `fts:drum-trigger` | `drum-trigger-engine`: its sound through, a note at each hit on its `midi` out (its track's MIDI, sent on by MIDI sends), late by how late it finds a hit | sound |
//! | `fts:nam` | `nam-engine`; the slot's state is the capture's `.nam` path | sound |
//! | `fts:amp-sim` | `amp-sim-engine`; the slot's state is its rig (`amp_sim::Rig` as JSON: an amp capture and maybe a cabinet IR) | sound |
//! | `fts:synth` | `synth-engine`, its native oscillator | MIDI |
//! | `fts:sampler` | `sampler-engine`; the slot's state is the instrument's `library.styx` path | MIDI |
//! | `fts:guide` | `guide-instrument`: the guide's click, count and cue notes; the slot's state is an FTS-GUIDE sample folder, or none for old Studio's synthesized kit | MIDI |
//! | `fts:signal` | `signal-engine`; the slot's state is the chain (a signal preset, as JSON); its parameters numbered as the Signal plug-in's (gains, bypass, macros, then every block's) | sound and MIDI |
//! | `fts:gain`, `fts:drive` | that one signal block, run by `signal-engine` | sound |
//!
//! Every engine's parameters are its contract's (`reverb::parameters()`, …),
//! by their number in its list; a block's values are all of them, so one
//! taken off the block goes back to the contract's default (`set_all`). A
//! block holds a value by number (normalized, as a slot did) or by its
//! contract's id (plain, as the chain editor writes it): a named one is
//! put at its place, normalized.
//!
//! **Which runs a block** ([`by_its_processor`]): its processor, when the
//! block is nothing but that processor and values it takes (numbered, or
//! named in its contract); otherwise a chain of that block alone, run by
//! `signal-engine` (a Signal block with an algorithm, a fallback, an
//! asset, or values the engine's contract hasn't, as a Signal rig writes
//! them). The engines and Signal's blocks are different DSP
//! (`comp-engine` against `plugin-processors`' comp): a block meant for
//! one is never quietly run by the other.
//! `fts:drive` is not the saturator: it's the signal block's bare preamp
//! (one shaper, drive in dB, five parameters of its own).

use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use effect_slot::Unavailable;
use std::collections::BTreeMap;

use parameters::{Normalized, ParameterId};
use plugin_host::{Format, InstanceAction, InstanceId, PluginError, PluginHost, PluginHostRef, PluginId};
use processor::Processor;
use project_graph::Takes;
use serde::Serialize;
use signal::Block;
use time::SampleRate;

/// The signal blocks a slot can hold on their own, as `fts:<name>`.
pub const BLOCKS: &[&str] = &["gain", "drive"];

/// The effects with an engine of their own that take sound (each an arm of
/// [`built_in`]).
pub const ENGINES: &[&str] = &[
    "reverb",
    "delay",
    "eq",
    "comp",
    "gate",
    "limiter",
    "saturation",
    "modulation",
    "pitch",
    "unison",
    "transient",
    "mic-modeling",
    "drum-trigger",
    "nam",
    "amp-sim",
];

/// What makes hosted plug-ins' sound: the host, and its implementation's
/// way to an instance's processor (the service has none: `plugin-host`);
/// and, when the host can, reloading rebuilt bundles.
pub struct Hosting {
    pub host: PluginHostRef,
    #[allow(clippy::type_complexity)]
    pub sound: Box<dyn Fn(InstanceId, f32) -> Result<Box<dyn Processor>, PluginError> + Send + Sync>,
    pub reloading: Option<plugin_host::ReloadingRef>,
}

/// CLAP plug-ins hosted by `host` (`clap-host`).
pub fn clap(host: &clap_host::ClapHost) -> Hosting {
    let sound = host.clone();
    Hosting {
        host: Arc::new(architect::Traced(host.clone())),
        sound: Box::new(move |instance, _rate| sound.processor(instance)),
        reloading: Some(Arc::new(architect::Traced(host.clone()))),
    }
}

/// Why a slot's effect couldn't be made.
#[derive(Debug, Clone, PartialEq, Serialize, thiserror::Error)]
#[serde(tag = "unmade", rename_all = "snake_case")]
pub enum Unmade {
    #[error(transparent)]
    NotAnEffectId { error: PluginError },
    #[error("there's no built-in effect {id}")]
    NoSuchBuiltIn { id: String },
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

/// [`make`], a panic in it caught: an effect whose making panics is
/// [`Unmade::Panicked`], so the graph is changed whole or not at all and
/// the next edit finds it as the engine left it.
pub fn make_caught(block: &Block, hosting: Option<&Hosting>, making: Making) -> Result<Made, Unmade> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make(block, hosting, making))).unwrap_or_else(|panic| {
        let why = panic
            .downcast_ref::<&str>()
            .map(|text| (*text).to_string())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(no message)".into());
        Err(Unmade::Panicked {
            id: block.kind.processor().to_string(),
            why,
        })
    })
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

/// A slot's effect, made: the processor for the graph, and what follows the
/// slot's parameter values into it.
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

/// Every built-in the registry makes: the engines, the instruments, a
/// signal chain and the signal blocks that stand alone in a slot.
pub fn built_ins() -> impl Iterator<Item = &'static str> {
    ENGINES.iter().chain(&["synth", "sampler", "signal"]).chain(BLOCKS).copied()
}

/// The built-ins that follow the transport: each has a `timeline` input of
/// its own (a synced reverb decay or pre-delay, a synced delay time, a
/// synced tremolo or wah). Every effect slot is on the transport's timeline
/// (its automation plays from it); these are the effects it passes it to.
#[cfg(test)]
const FOLLOW_THE_TRANSPORT: &[&str] = &["reverb", "delay", "modulation"];

/// The built-ins that put out MIDI: each has a `midi` output, part of its
/// track's MIDI (and so sent on by the track's MIDI sends).
pub const PUT_OUT_MIDI: &[&str] = &["drum-trigger"];

/// Whether `block`'s effect puts out MIDI, without making it.
pub fn midi_out(block: &Block) -> bool {
    let id = block.kind.processor();
    id.format == Format::BuiltIn && PUT_OUT_MIDI.contains(&id.id.as_str())
}

/// The built-ins with a `key` input (a sidechain): a send into their
/// track's channels 3 and up goes there.
pub const TAKE_A_KEY: &[&str] = &["gate"];

/// Whether `block`'s effect has a `key` input, without making it.
pub fn key_in(block: &Block) -> bool {
    let id = block.kind.processor();
    id.format == Format::BuiltIn && TAKE_A_KEY.contains(&id.id.as_str())
}

/// Whether `block`'s effect follows the transport, without making it.
#[cfg(test)]
fn timeline(block: &Block) -> bool {
    let id = block.kind.processor();
    id.format == Format::BuiltIn && FOLLOW_THE_TRANSPORT.contains(&id.id.as_str())
}

/// A built-in's parameters, its contract's list: a parameter's place is its
/// number on the block. `None` for a signal chain (numbered as the Signal
/// plug-in exposes itself) or anything not built in.
pub fn parameters_of(block: &Block) -> Option<Vec<parameters::Parameter>> {
    listed(block).map(|listed| listed.as_ref().clone())
}

/// Each built-in's list, made once: they never change, and making one
/// (its names and choices written out) was half of following a project
/// (going to another song of a setlist took 120 ms of it).
// layout:allow(static) a memo of the built-ins' constant parameter lists, made once each, never changed
static LISTED: std::sync::LazyLock<Mutex<BTreeMap<String, Option<Arc<Vec<parameters::Parameter>>>>>> =
    std::sync::LazyLock::new(Mutex::default);

/// [`parameters_of`], shared.
fn listed(block: &Block) -> Option<Arc<Vec<parameters::Parameter>>> {
    let id = Some(block.kind.processor()).filter(|id| id.format == Format::BuiltIn)?;
    // A rig's list depends on the block (whether it holds patches).
    let key = match id.id.as_str() {
        "signal" | crate::rig::NAME => format!("{}:{}", id.id, crate::rig::holds_patches(block)),
        other => other.to_owned(),
    };
    let mut memo = LISTED.lock().unwrap_or_else(PoisonError::into_inner);
    memo.entry(key).or_insert_with(|| made_list(block, &id.id).map(Arc::new)).clone()
}

fn made_list(block: &Block, id: &str) -> Option<Vec<parameters::Parameter>> {
    Some(match id {
        "reverb" => reverb::parameters(),
        "delay" => delay::parameters(),
        "eq" => eq::parameters(),
        "comp" => comp::parameters(),
        "gate" => gate::parameters(),
        "limiter" => limiter::parameters(),
        "saturation" => saturation::parameters(),
        "modulation" => modulation::parameters(),
        "pitch" => pitch::parameters(),
        "unison" => unison::parameters(),
        "transient" => transient::parameters(),
        "mic-modeling" => mic_modeling::parameters(),
        "drum-trigger" => drum_trigger::parameters(),
        "nam" => nam::parameters(),
        "amp-sim" => amp_sim::parameters(),
        "synth" => synth::parameters(),
        "sampler" => sampler::parameters(),
        "signal" | crate::rig::NAME if crate::rig::holds_patches(block) => vec![crate::rig::patch_parameter()],
        _ => return None,
    })
}

/// What `block`'s effect takes in, without making it: `Takes::Audio` for
/// one that can't be made (its node passes sound through).
pub fn takes(block: &Block, hosting: Option<&Hosting>) -> Takes {
    // In a chain of it alone: an effect (a chain's MIDI is its own
    // instrument layers', which one block has none of).
    if !by_its_processor(block) {
        return Takes::Audio;
    }
    let id = block.kind.processor();
    if id.format == Format::BuiltIn {
        match id.id.as_str() {
            "synth" | "sampler" | "guide" => return Takes::Midi,
            "signal" => return Takes::AudioAndMidi,
            name if ENGINES.contains(&name) || BLOCKS.contains(&name) => return Takes::Audio,
            // Another built-in: the host's to describe, if one runs.
            _ => {}
        }
    }
    let Some(described) = hosting.and_then(|hosting| hosting.host.describe(id).ok()) else {
        return Takes::Audio;
    };
    let sound_in = described.ports.audio_in.iter().any(|port| port.main);
    match (sound_in, described.ports.midi_in) {
        (true, true) => Takes::AudioAndMidi,
        (false, true) => Takes::Midi,
        (_, false) => Takes::Audio,
    }
}

/// Make `block`'s effect, or say why not: by its processor
/// ([`by_its_processor`]), its named values put at their numbers; or in a
/// chain of it alone.
pub fn make(block: &Block, hosting: Option<&Hosting>, making: Making) -> Result<Made, Unmade> {
    if !by_its_processor(block) {
        let mut chain = Block::signal(block.id.clone(), project_graph::effects::SIGNAL);
        chain.state = Some(serde_json::to_string(&chain_of_one(block)).expect("a chain is plain data"));
        return built_in(project_graph::effects::SIGNAL, &chain, making);
    }
    let made = by_processor(block, hosting, making)?;
    let Some(contract) = listed(block) else { return Ok(made) };
    let set = made.parameters;
    Ok(Made {
        parameters: Box::new(move |values: &Values| {
            let placed: Values = values
                .iter()
                .filter_map(|(key, value)| place(&contract, key, *value))
                .map(|(number, value)| (number.to_string(), value))
                .collect();
            set(&placed)
        }),
        ..made
    })
}

fn by_processor(block: &Block, hosting: Option<&Hosting>, making: Making) -> Result<Made, Unmade> {
    let id = block.kind.processor();
    if id.format == Format::BuiltIn {
        match (built_in(&id.id, block, making), hosting) {
            // A built-in this registry doesn't make may be the host's.
            (Err(Unmade::NoSuchBuiltIn { .. }), Some(hosting)) => return hosted(id, hosting, making),
            (made, _) => return made,
        }
    }
    let hosting = hosting.ok_or_else(|| Unmade::NoHost { id: id.to_string() })?;
    hosted(id, hosting, making)
}

/// The node in its place when it can't be made: the ports it was wired for.
pub fn unavailable(takes: Takes) -> Box<dyn Processor> {
    Box::new(Unavailable::new(takes.audio(), takes.midi()))
}

/// A block's numbered values as an engine's controller takes them:
/// (number, position).
fn slot_values(values: &Values) -> impl Iterator<Item = (u32, Normalized)> + '_ {
    values
        .iter()
        .filter_map(|(key, value)| Some((project_graph::effects::numbered(key)?, Normalized::new(*value))))
}

/// Where value `key` goes in `contract`: its number, and its value as a
/// position. A number is its own place, its value one already; a name is
/// the contract's parameter with that id, its plain value normalized.
fn place(contract: &[parameters::Parameter], key: &str, value: f64) -> Option<(u32, f64)> {
    if let Some(number) = project_graph::effects::numbered(key) {
        return Some((number, value));
    }
    let at = contract.iter().position(|parameter| signal::parameter_key(&parameter.id) == key)?;
    Some((at as u32, contract[at].normalize(value).get()))
}

/// Whether `block` is run by its processor: nothing but a processor and
/// values it takes (numbered; or named in a built-in's contract). Else
/// [`make`] runs it in a chain of it alone.
pub fn by_its_processor(block: &Block) -> bool {
    let plain = block.algorithm.is_none()
        && block.key.is_none()
        && block.asset.is_none()
        && block.requires.is_none()
        && block.fallback.is_none()
        && block.phase.is_none()
        && block.module.is_none()
        && block.analysis.is_none();
    let contract = listed(block);
    let contract: &[parameters::Parameter] = contract.as_deref().map_or(&[], Vec::as_slice);
    plain && block.params.keys().all(|key| place(contract, key, 0.0).is_some())
}

/// A chain of `block` alone, as it's run when its processor can't take it
/// (its bypass and wet are its slot's, around the chain).
pub fn chain_of_one(block: &Block) -> signal::Chain {
    let mut alone = block.clone();
    (alone.bypass, alone.unloaded, alone.wet) = (false, false, 1.0);
    signal::Chain::serial(block.id.clone(), vec![alone])
}

/// An engine made from its `(controller, processor)` pair: its processor,
/// and its slot's values all set through the controller every time (a value
/// taken off goes back to the contract's default). A controller that hands
/// new chains over by command can be busy: that change is dropped, and the
/// slot's next change sends all again. `collect` frees what came back.
macro_rules! made {
    ($pair:expr) => {{
        let (controller, processor) = $pair;
        let most_latency = processor::Processor::latency(&processor);
        return Ok(Made {
            processor: Box::new(processor),
            parameters: Box::new(move |values: &Values| {
                #[allow(clippy::let_unit_value)]
                let _ = controller.set_all(slot_values(values));
                None
            }),
            most_latency,
            collect: Box::new(|| {}),
            instance: None,
        });
    }};
    ($pair:expr, collect) => {{
        let (controller, processor) = $pair;
        let controller = std::sync::Arc::new(controller);
        let kept = std::sync::Arc::clone(&controller);
        let most_latency = processor::Processor::latency(&processor);
        return Ok(Made {
            processor: Box::new(processor),
            parameters: Box::new(move |values: &Values| {
                #[allow(clippy::let_unit_value)]
                let _ = controller.set_all(slot_values(values));
                controller.collect();
                None
            }),
            most_latency,
            collect: Box::new(move || {
                kept.collect();
            }),
            instance: None,
        });
    }};
    // An engine whose latency follows its values: its controller says the
    // latency they ask for, and the most it can be.
    ($pair:expr, latency_collect) => {{
        let (controller, processor) = $pair;
        let controller = std::sync::Arc::new(controller);
        let kept = std::sync::Arc::clone(&controller);
        let most_latency = controller.most_latency();
        return Ok(Made {
            processor: Box::new(processor),
            parameters: Box::new(move |values: &Values| {
                let _ = controller.set_all(slot_values(values));
                controller.collect();
                Some(controller.latency())
            }),
            most_latency,
            collect: Box::new(move || {
                kept.collect();
            }),
            instance: None,
        });
    }};
    ($pair:expr, latency) => {{
        let (controller, processor) = $pair;
        let most_latency = controller.most_latency();
        return Ok(Made {
            processor: Box::new(processor),
            parameters: Box::new(move |values: &Values| {
                #[allow(clippy::let_unit_value)]
                let _ = controller.set_all(slot_values(values));
                Some(controller.latency())
            }),
            most_latency,
            collect: Box::new(|| {}),
            instance: None,
        });
    }};
}

fn built_in(name: &str, block: &Block, making: Making) -> Result<Made, Unmade> {
    let failed = |why: String| Unmade::Failed {
        id: block.kind.processor().to_string(),
        why,
    };
    match name {
        "reverb" => made!(reverb_engine::Reverb::new(making.rate, making.max_frames), collect),
        "delay" => made!(delay_engine::Delay::new(making.rate, making.max_frames), collect),
        "eq" => made!(eq_engine::Eq::new(making.rate, making.max_frames), latency),
        "comp" => made!(comp_engine::Comp::new(making.rate, making.max_frames), latency),
        "gate" => made!(gate_engine::Gate::new(making.rate), latency),
        "limiter" => made!(limiter_engine::Limiter::new(making.rate, making.max_frames)),
        "saturation" => made!(saturation_engine::Saturation::new(making.rate, making.max_frames), latency),
        "modulation" => made!(modulation_engine::Modulation::new(making.rate, making.max_frames), collect),
        "pitch" => made!(pitch_engine::Pitch::new(making.rate, making.max_frames), latency_collect),
        "unison" => made!(unison_engine::Unison::new(making.rate, making.max_frames), latency),
        "transient" => made!(transient_engine::Transient::new(making.rate)),
        "mic-modeling" => {
            // The models are private files, installed where old Studio put them.
            let env = std::env::var_os;
            let folder = mic_modeling_engine::models_folder(env("FTS_MIC_MODELS"), env("XDG_DATA_HOME"), env("HOME"));
            let pair = mic_modeling_engine::Mic::new(making.rate, mic_modeling_engine::installed(folder))
                .map_err(|why| failed(why.to_string()))?;
            made!(pair, collect)
        }
        "drum-trigger" => made!(drum_trigger_engine::Trigger::new(making.rate, making.max_frames), latency_collect),
        "nam" => {
            let capture = block.state.as_deref().ok_or_else(|| failed("its state names no capture".into()))?;
            let (controller, processor) = nam_engine::NeuralAmp::new(making.rate, making.max_frames);
            controller.load(Path::new(capture)).map_err(|why| failed(why.to_string()))?;
            made!((controller, processor), collect)
        }
        "amp-sim" => {
            let text = block.state.as_deref().ok_or_else(|| failed("its state names no rig".into()))?;
            let rig: amp_sim::Rig = serde_json::from_str(text).map_err(|why| failed(why.to_string()))?;
            let (controller, processor) = amp_sim_engine::AmpSim::new(making.rate, making.max_frames);
            controller.load(&rig).map_err(|why| failed(why.to_string()))?;
            made!((controller, processor), collect)
        }
        "synth" => {
            let (controller, processor) = synth_engine::Synth::new(making.max_frames, making.rate.hz() as f32);
            let oscillator = synth_dsp::NativeOscillator::new(making.rate.hz());
            controller
                .play(Box::new(oscillator))
                .map_err(|_| failed("its generator wasn't taken".into()))?;
            made!((controller, processor), collect)
        }
        // No folder: old Studio's synthesized kit, what its references played.
        "guide" => {
            let kit = match block.state.as_deref() {
                Some(folder) => guide_instrument::Kit::from_folder(Path::new(folder), making.rate.hz()),
                None => guide_instrument::Kit::synthesized(making.rate.hz()),
            };
            Ok(Made {
                processor: Box::new(guide_instrument::GuideInstrument::new(kit)),
                parameters: Box::new(|_: &Values| None),
                most_latency: 0,
                collect: Box::new(|| {}),
                instance: None,
            })
        }
        "sampler" => {
            let spec = block
                .state
                .as_deref()
                .ok_or_else(|| failed("its state names no instrument".into()))?;
            let spec = Path::new(spec);
            let mut bank = sampler_bank::SamplerBank::new(making.rate.hz());
            bank.load_instrument("slot", spec, spec.parent(), "", "")
                .map_err(|why| failed(why.to_string()))?;
            bank.preload_instrument("slot").map_err(|why| failed(why.to_string()))?;
            let (controller, processor) = sampler_engine::Sampler::new(making.max_frames);
            controller.play(bank).map_err(|_| failed("its bank wasn't taken".into()))?;
            made!((controller, processor), collect)
        }
        // A chain's parameters are numbered as the Signal plug-in exposes
        // itself (`signal_engine::with_slot`): its gains, bypass and macros,
        // then every block's.
        // One holding patches (a live rig): every patch made now, one
        // playing (`crate::rig`; the graph keeps their control: `parts::mix`).
        "signal" | crate::rig::NAME if crate::rig::holds_patches(block) => crate::rig::make(block, making).map(|(_, made)| made),
        "signal" => {
            let text = block.state.as_deref().ok_or_else(|| failed("its state holds no chain".into()))?;
            let preset: signal::Chain = serde_json::from_str(text).map_err(|why| failed(why.to_string()))?;
            made!(signal_chain(&preset, making).map_err(failed)?, collect)
        }
        crate::rig::NAME => Err(failed("its state holds no patches".into())),
        block if BLOCKS.contains(&block) => made!(signal_chain(&one_block(block), making).map_err(failed)?, collect),
        other => Err(Unmade::NoSuchBuiltIn {
            id: format!("fts:{other}"),
        }),
    }
}

/// A chain of one signal block, `name`, at its defaults.
pub fn one_block(name: &str) -> signal::Chain {
    signal::Chain {
        name: name.into(),
        inputs: 2,
        outputs: 2,
        lanes: vec![signal::Layer {
            name: "Main".into(),
            input: vec![0, 1],
            output: 0,
            blocks: vec![signal::Block::signal(name, name)],
            ..signal::Layer::default()
        }],
        macros: Vec::new(),
        bypass: false,
    }
}

/// What a chain's blocks load (a cabinet's impulse response, a capture):
/// the files their assets name, read from disk when the chain is built.
struct Files;

impl signal_dsp::SignalHost for Files {
    fn load_file(&self, asset: &signal::AssetRef) -> Result<Vec<u8>, signal_dsp::host::HostError> {
        std::fs::read(&asset.path).map_err(|_| signal_dsp::host::HostError::NotFound(asset.path.clone()))
    }
}

/// `preset` built and installed in a signal chain on the engine, and its
/// slot's parameters. Every block must build: one that doesn't is a
/// failure, not a quieter chain.
fn signal_chain(preset: &signal::Chain, making: Making) -> Result<(signal_engine::SlotParameters, signal_engine::SignalChain), String> {
    let factories: [&dyn signal_dsp::BlockFactory; 1] = [&signal_dsp::BuiltinFactory];
    let options = signal_dsp::BuildOptions {
        sample_rate: making.rate.hz() as f32,
        max_block: making.max_frames as usize,
        port: None,
        factories: &factories,
        host: &Files,
    };
    let (graph, report) = signal_dsp::graph::build(preset, &options);
    if !report.all_active() {
        return Err(format!("{:?}", report.blocks));
    }
    Ok(signal_engine::with_slot(making.max_frames, graph))
}

fn hosted(id: PluginId, hosting: &Hosting, making: Making) -> Result<Made, Unmade> {
    let host_error = |error| Unmade::Host { error };
    let host = &hosting.host;
    host.describe(id.clone()).map_err(host_error)?;
    let instance = host.instantiate(id).map_err(host_error)?;
    let started = host
        .execute(InstanceAction::Activate {
            instance,
            rate: making.rate.hz(),
            max_frames: making.max_frames,
        })
        .and_then(|()| host.execute(InstanceAction::StartProcessing { instance }))
        .and_then(|()| (hosting.sound)(instance, making.rate.hz() as f32));
    let processor = match started {
        Ok(processor) => processor,
        Err(error) => {
            // Its instance is of no use: let it go before saying why.
            let _ = host.release(instance);
            return Err(Unmade::Host { error });
        }
    };
    let parameters = host.parameters(instance).map_err(host_error)?;
    let ids: Vec<ParameterId> = parameters.into_iter().map(|parameter| parameter.id).collect();
    let host = Arc::clone(host);
    // A hosted plug-in may restart with another latency while it plays:
    // its slot's dry line has room for a second of it (or more, if it
    // starts longer).
    let most_latency = processor.latency().max(making.rate.hz());
    Ok(Made {
        processor,
        parameters: Box::new(move |values: &Values| {
            for (index, value) in slot_values(values) {
                if let Some(id) = ids.get(index as usize) {
                    // A value the plug-in refuses leaves it as it was.
                    let _ = host.set_value(instance, id.clone(), value);
                }
            }
            None
        }),
        most_latency,
        collect: Box::new(|| {}),
        instance: Some(instance),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A built-in has a `timeline` input exactly when it's said to follow
    /// the transport (one that has it and isn't listed would never hear
    /// the tempo; one listed without it would be refused by the graph), and
    /// a `midi` output exactly when it's said to put out MIDI, and a `key`
    /// input exactly when it's said to take one.
    #[test]
    fn the_built_ins_that_follow_the_transport_are_the_ones_with_a_timeline() {
        let making = Making {
            rate: SampleRate::constant(48_000),
            max_frames: 512,
        };
        for name in ENGINES {
            let block = Block::signal("1", *name);
            // One that needs files it hasn't (a capture, a model) says so: nothing to look at.
            let Ok(made) = make(&block, None, making) else { continue };
            let timeline = made
                .processor
                .ports()
                .iter()
                .any(|port| port.name == "timeline" && port.kind.is::<transport::Timeline>());
            assert_eq!(timeline, FOLLOW_THE_TRANSPORT.contains(name), "{name}");
            assert_eq!(timeline, super::timeline(&block), "{name}");
            let midi_out = made
                .processor
                .ports()
                .iter()
                .any(|port| port.name == "midi" && port.direction == processor::Direction::Output && port.kind.is::<midi::Midi>());
            assert_eq!(midi_out, PUT_OUT_MIDI.contains(name), "{name}");
            assert_eq!(midi_out, super::midi_out(&block), "{name}");
            let key = made
                .processor
                .ports()
                .iter()
                .any(|port| port.name == "key" && port.direction == processor::Direction::Input && port.kind.is::<audio::Audio>());
            assert_eq!(key, TAKE_A_KEY.contains(name), "{name}");
            assert_eq!(key, super::key_in(&block), "{name}");
        }
    }
}
