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
//! Studio's own built-ins (`fts:reverb`, `fts:sampler`, …) are the
//! [`effect_making::BuiltIns`] the app's assembly gives the engine
//! (`built-in-effects`); an `fts:` id it doesn't make goes to the host,
//! which may serve built-ins of its own. The engine's own are the signal
//! chain and the signal blocks that stand alone:
//!
//! | id | what | takes |
//! |---|---|---|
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
//! them). A name neither has, on an effect only the engines have, is left
//! out and said (`parts::outside::unread`): the effect plays with the rest
//! of its values. The engines and Signal's blocks are different DSP
//! (`comp-engine` against `plugin-processors`' comp): a block meant for
//! one is never quietly run by the other.
//! `fts:drive` is not the saturator: it's the signal block's bare preamp
//! (one shaper, drive in dB, five parameters of its own).

use std::sync::Arc;

use effect_slot::Unavailable;

use parameters::ParameterId;
use plugin_host::{Format, InstanceAction, PluginHost, PluginId};
use signal::Block;

use effect_making::slot_values;
pub(crate) use effect_making::{BuiltInsRef, Collect, EffectStatus, Hosting, Made, Making, Parameters, Unmade, Values};
use processor::Processor;
use project_graph::Takes;

/// The signal blocks a slot can hold on their own, as `fts:<name>`.
pub const BLOCKS: &[&str] = &["gain", "drive", "align"];

/// [`make`], a panic in it caught: an effect whose making panics is
/// [`Unmade::Panicked`], so the graph is changed whole or not at all and
/// the next edit finds it as the engine left it.
pub fn make_caught(block: &Block, built_ins: &BuiltInsRef, hosting: Option<&Hosting>, making: Making) -> Result<Made, Unmade> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make(block, built_ins, hosting, making))).unwrap_or_else(|panic| {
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

/// Every built-in the registry makes: the app's (the engines, the
/// instruments), a signal chain and the signal blocks that stand alone in
/// a slot.
pub fn built_ins(built_ins: &BuiltInsRef) -> Vec<&'static str> {
    built_ins
        .names()
        .into_iter()
        .chain(["signal"])
        .chain(BLOCKS.iter().copied())
        .collect()
}

/// Whether `block`'s effect puts out MIDI, without making it.
pub fn midi_out(block: &Block, built_ins: &BuiltInsRef) -> bool {
    let id = block.kind.processor();
    id.format == Format::BuiltIn && built_ins.midi_out(&id.id)
}

/// Whether `block`'s effect has a `key` input, without making it: a
/// built-in that takes one, or a hosted plug-in with a sidechain
/// (`plugin_host::Ports::key_input`), made by its processor; or any whose
/// modulation follows it.
pub fn key_in(block: &Block, built_ins: &BuiltInsRef, hosting: Option<&Hosting>) -> bool {
    if follows_its_key(block) {
        return true;
    }
    let id = block.kind.processor();
    if id.format == Format::BuiltIn {
        return built_ins.key_in(&id.id);
    }
    by_its_processor(block, built_ins)
        && hosting
            .and_then(|hosting| hosting.host.find(id))
            .is_some_and(|described| described.ports.key_input().is_some())
}

/// Whether one of `block`'s modulation routes follows its sidechain.
pub fn follows_its_key(block: &Block) -> bool {
    let listens = |route: &parameter_modulation::Route| route.enabled && route.source.listens_to_the_key();
    block.modulation.iter().any(listens)
}

/// Whether `block`'s effect takes live notes apart from its track's
/// (`plugin_audio::LIVE`): a hosted CLAP that takes notes, in the engine or
/// in its sandbox (`timeline-notes.draft/1`: live notes are marked
/// `CLAP_EVENT_IS_LIVE`). Live input then goes to that port.
pub fn live_in(block: &Block, built_ins: &BuiltInsRef, hosting: Option<&Hosting>) -> bool {
    let id = block.kind.processor();
    id.format == Format::Clap
        && by_its_processor(block, built_ins)
        && hosting
            .and_then(|hosting| hosting.host.find(id))
            .is_some_and(|described| described.ports.midi_in)
}

/// A built-in's parameters, its contract's list: a parameter's place is its
/// number on the block. `None` for a signal chain (numbered as the Signal
/// plug-in exposes itself) or anything not built in.
pub fn parameters_of(block: &Block, built_ins: &BuiltInsRef) -> Option<Vec<parameters::Parameter>> {
    listed(block, built_ins).map(|listed| listed.as_ref().clone())
}

/// [`parameters_of`], shared: a built-in's list is the app's, made once
/// there; a Signal fx holding patches has its one patch value.
fn listed(block: &Block, built_ins: &BuiltInsRef) -> Option<Arc<Vec<parameters::Parameter>>> {
    let id = Some(block.kind.processor()).filter(|id| id.format == Format::BuiltIn)?;
    match id.id.as_str() {
        "signal" | crate::rig::NAME if crate::rig::holds_patches(block) => Some(Arc::new(vec![crate::rig::patch_parameter()])),
        "signal" | crate::rig::NAME => None,
        name => built_ins.parameters(name),
    }
}

/// A setting of a block: what it is, and the plain value it's held at.
pub(crate) type Held = (parameters::Parameter, f64);

/// The settings of `block`, one of our own effects, as whatever runs it reads
/// them ([`by_its_processor`]): its contract's, or those of the Signal block it
/// is run as. `None` for a whole chain, a rig or anything not ours.
pub fn settings_of(block: &Block, built_ins: &BuiltInsRef) -> Option<Vec<Held>> {
    let contract = listed(block, built_ins);
    if let Some(contract) = contract.filter(|_| by_its_processor(block, built_ins) || !in_a_chain(block, built_ins)) {
        let held = |at: usize| block.held(&contract, at).unwrap_or(contract[at].default);
        return Some((0..contract.len()).map(|at| (contract[at].clone(), held(at))).collect());
    }
    if block.kind.processor().format != Format::BuiltIn || !in_a_chain(block, built_ins) {
        return None;
    }
    let alone = built_ins.chain_listed(&chain_of_one(block));
    let held = |one: &effect_making::ChainParameter| {
        let by_name = block.params.get(&signal::parameter_key(&one.parameter.id)).copied();
        let by_number = || block.params.get(&one.number.to_string());
        let placed = || by_number().map(|at| one.parameter.plain(parameters::Normalized::new(*at)));
        by_name.or_else(placed).unwrap_or(one.parameter.default)
    };
    (!alone.is_empty()).then(|| alone.iter().map(|one| (one.parameter.clone(), held(one))).collect())
}

/// The parameters of the blocks in `block`, a whole chain run as one effect
/// (its state), as that numbers them.
pub fn in_chain(block: &Block, built_ins: &BuiltInsRef) -> Vec<effect_making::ChainParameter> {
    let chain = block.state.as_deref().and_then(|text| serde_json::from_str(text).ok());
    chain.map(|chain| built_ins.chain_listed(&chain)).unwrap_or_default()
}

/// What `block`'s effect takes in, without making it: `Takes::Audio` for
/// one that can't be made (its node passes sound through).
pub fn takes(block: &Block, built_ins: &BuiltInsRef, hosting: Option<&Hosting>) -> Takes {
    // In a chain of it alone: an effect (a chain's MIDI is its own
    // instrument layers', which one block has none of).
    if !by_its_processor(block, built_ins) {
        return Takes::Audio;
    }
    let id = block.kind.processor();
    if id.format == Format::BuiltIn {
        match id.id.as_str() {
            "signal" => return Takes::AudioAndMidi,
            name if BLOCKS.contains(&name) => return Takes::Audio,
            name => {
                if let Some(takes) = built_ins.takes(name) {
                    return takes;
                }
                // Another built-in: the host's to describe, if one runs.
            }
        }
    }
    let Some(described) = hosting.and_then(|hosting| hosting.host.find(id)) else {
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
pub fn make(block: &Block, built_ins: &BuiltInsRef, hosting: Option<&Hosting>, making: Making) -> Result<Made, Unmade> {
    if !by_its_processor(block, built_ins) {
        let mut chain = Block::signal(block.id.clone(), project_graph::effects::SIGNAL);
        chain.state = Some(serde_json::to_string(&chain_of_one(block)).expect("a chain is plain data"));
        return built_in(project_graph::effects::SIGNAL, &chain, built_ins, making);
    }
    let made = by_processor(block, built_ins, hosting, making)?;
    let Some(contract) = listed(block, built_ins) else {
        return Ok(made);
    };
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

fn by_processor(block: &Block, built_ins: &BuiltInsRef, hosting: Option<&Hosting>, making: Making) -> Result<Made, Unmade> {
    let id = block.kind.processor();
    if id.format == Format::BuiltIn {
        match (built_in(&id.id, block, built_ins, making), hosting) {
            // A built-in this registry doesn't make may be the host's.
            (Err(Unmade::NoSuchBuiltIn { .. }), Some(hosting)) => return hosted(id, block.state.as_deref(), hosting, making),
            (made, _) => return made,
        }
    }
    if silent_in_session(&id) {
        return Ok(silent_no_op());
    }
    let hosting = hosting.ok_or_else(|| Unmade::NoHost { id: id.to_string() })?;
    hosted(id, block.state.as_deref(), hosting, making)
}

/// REAPER's own instruments Session doesn't play (ReaSynth, ReaSamplOmatic5000,
/// by their files on each platform): played as silent no-ops, by choice,
/// so they're neither hosted nor reported as missing. A REAPER project's
/// drum triggers feed them; what they're played on is the track's sound.
fn silent_in_session(id: &PluginId) -> bool {
    const SILENT: [&str; 2] = ["reasynth", "reasamplomatic"];
    id.format == Format::Vst
        && SILENT.iter().any(|stem| {
            let file = id.id.to_ascii_lowercase();
            file.strip_prefix(stem)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.') || rest.starts_with("64"))
        })
}

/// A silent no-op: the track's sound passes through and nothing is added.
fn silent_no_op() -> Made {
    Made {
        compressor_meters: None,
        feeds: None,
        processor: Box::new(SilentNoOp::new()),
        parameters: Box::new(|_: &effect_making::Values| None),
        most_latency: 0,
        collect: Box::new(|| {}),
        chords: None,
        state: None,
        strike: None,
        instance: None,
    }
}

/// [`silent_no_op`]'s processor: [`Unavailable`]'s pass-through, named for
/// what it is (it isn't a plug-in that failed).
pub(crate) struct SilentNoOp(Unavailable);

impl SilentNoOp {
    /// In place of an instrument on a track: its sound in, the same out.
    pub(crate) const fn new() -> SilentNoOp {
        SilentNoOp(Unavailable::new(true, false))
    }
}

impl Processor for SilentNoOp {
    fn name(&self) -> &'static str {
        "silent no-op"
    }

    fn ports(&self) -> &[processor::Port] {
        self.0.ports()
    }

    fn process(&mut self, block: &time::Block, inputs: &processor::Inputs<'_>, outputs: &mut processor::Outputs<'_>) {
        self.0.process(block, inputs, outputs);
    }
}

/// The node in its place when it can't be made: the ports it was wired for.
/// `keyed`: a send keys its sidechain ([`key_in`]), so it has the `key`
/// input the send is wired to.
pub fn unavailable(takes: Takes, keyed: bool) -> Box<dyn Processor> {
    Box::new(if takes == Takes::Notes {
        Unavailable::notes()
    } else if keyed {
        Unavailable::keyed(takes.midi())
    } else {
        Unavailable::new(takes.audio(), takes.midi())
    })
}

/// Where value `key` goes in `contract`: its number, and its value as a
/// position. A number is its own place, its value one already; a name is
/// the contract's parameter with that id, its plain value normalized.
pub(crate) fn place(contract: &[parameters::Parameter], key: &str, value: f64) -> Option<(u32, f64)> {
    if let Some(number) = project_graph::effects::numbered(key) {
        return Some((number, value));
    }
    let at = contract.iter().position(|parameter| signal::parameter_key(&parameter.id) == key)?;
    Some((at as u32, contract[at].normalize(value).get()))
}

/// Whether `block` is run by its processor: nothing but a processor and
/// values it takes (numbered; or named in a built-in's contract). Else
/// [`make`] runs it in a chain of it alone.
pub fn by_its_processor(block: &Block, built_ins: &BuiltInsRef) -> bool {
    // The MIDI player consumes the group and its timing offsets. The
    // sampler still needs its own MIDI input and separate mic outputs.
    let hits = project_graph::hit_group(block).is_some();
    let plain = block.algorithm.is_none()
        // A hosted plug-in's key is its sidechain, and so is a built-in's that
        // says so (`sidechain`, `sidechain:5-6`): what sends into its track's
        // channels 3 and up feed. Any other is a layer to listen to.
        && block.key.as_deref().is_none_or(|key| {
            hits || block.kind.processor().format != Format::BuiltIn || key == "sidechain" || key.starts_with("sidechain:")
        })
        && block.asset.is_none()
        && block.requires.is_none()
        && block.fallback.is_none()
        // Phase and module controls belong to the graph, not the insert.
        && block.analysis.is_none();
    let contract = listed(block, built_ins);
    if contract.is_none() && only_in_a_chain(block, built_ins) {
        return false;
    }
    // Signal's chain has no such block: a chain of it would play nothing of
    // it, for one name it can't read either.
    let only_here = contract.is_some() && !in_a_chain(block, built_ins);
    let contract: &[parameters::Parameter] = contract.as_deref().map_or(&[], Vec::as_slice);
    plain
        && block
            .params
            .keys()
            .all(|key| only_here || place(contract, key, 0.0).is_some() || (hits && moves_a_hit(key)))
}

/// Whether value `key` of a sampler playing a hit group is how early one
/// pad's hits play: the MIDI player's to read, not the sampler's.
pub(crate) fn moves_a_hit(key: &str) -> bool {
    key.strip_prefix("align_ms_").is_some_and(|pad| pad.parse::<u8>().is_ok())
}

/// Whether `block` is a built-in only Signal's own chain makes (a cabinet):
/// it has no processor of its own, with a file or without.
fn only_in_a_chain(block: &Block, built_ins: &BuiltInsRef) -> bool {
    let id = block.kind.processor();
    id.format == Format::BuiltIn && !BLOCKS.contains(&id.id.as_str()) && in_a_chain(block, built_ins)
}

/// Whether Signal's own chain makes blocks of `block`'s kind.
fn in_a_chain(block: &Block, built_ins: &BuiltInsRef) -> bool {
    built_ins.chain_parameters(&block.kind.processor().id, None).is_some()
}

/// A chain of `block` alone, as it's run when its processor can't take it
/// (its bypass and wet are its slot's, around the chain; its view is the
/// window's).
pub fn chain_of_one(block: &Block) -> signal::Chain {
    let mut alone = block.clone().without_view();
    (alone.bypass, alone.unloaded, alone.wet) = (false, false, 1.0);
    signal::Chain::serial(block.id.clone(), vec![alone])
}

/// Built-in `name` for `block`: the engine's own (a signal chain, a signal
/// block alone, a Signal fx holding patches), else the app's.
fn built_in(name: &str, block: &Block, built_ins: &BuiltInsRef, making: Making) -> Result<Made, Unmade> {
    let failed = |why: String| Unmade::Failed {
        id: block.kind.processor().to_string(),
        why,
    };
    match name {
        // A chain's parameters are numbered as the Signal plug-in exposes
        // itself (`signal_engine::with_slot`): its gains, bypass and macros,
        // then every block's.
        // One holding patches (a live rig): every patch made now, one
        // playing (`crate::rig`; the graph keeps their control: `parts::mix`).
        "signal" | crate::rig::NAME if crate::rig::holds_patches(block) => crate::rig::make(block, built_ins, making).map(|(_, made)| made),
        "signal" => {
            let text = block.state.as_deref().ok_or_else(|| failed("its state holds no chain".into()))?;
            let preset: signal::Chain = serde_json::from_str(text).map_err(|why| failed(why.to_string()))?;
            built_ins.chain(&preset, making).map_err(failed)
        }
        crate::rig::NAME => Err(failed("its state holds no patches".into())),
        block_name if BLOCKS.contains(&block_name) => built_ins.chain(&one_block(block_name), making).map_err(failed),
        other => built_ins.make(other, block, making),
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
        macro_set: Default::default(),
    }
}

/// Plug-in `id` with its `state`, when the host has it; else, for a VST2
/// (no host here plays one), the VST3 of the same plug-in with the VST2's
/// chunk as its state ([`plugin_host::stand_in`]); else why not. A VST3
/// not found yet while the plug-ins are being scanned may still be: the
/// slot is made again as the scan finds more ([`PluginError::Scanning`]).
///
/// [`PluginError::Scanning`]: plugin_host::PluginError::Scanning
fn found_or_stood_in(
    hosting: &Hosting,
    id: PluginId,
    state: Option<Vec<u8>>,
) -> Result<(PluginId, Option<plugin_host::State>), plugin_host::PluginError> {
    let host = &hosting.host;
    let missing = match host.describe(id.clone()) {
        Ok(_) => return Ok((id, state.map(plugin_host::State))),
        Err(missing) => missing,
    };
    let Some(found) = plugin_host::stand_in(&id, state.as_deref(), &host.plugins()) else {
        let scanning = id.format == Format::Vst && hosting.catalog.as_deref().is_some_and(plugin_host::PluginCatalog::scanning);
        return Err(if scanning {
            plugin_host::PluginError::Scanning { id: id.to_string() }
        } else {
            missing
        });
    };
    tracing::info!(vst2 = %id, vst3 = %found.id, "a VST2 played by its VST3");
    host.describe(found.id.clone())?;
    Ok((found.id, found.state))
}

/// `bytes`, the state kept for a block of plug-in `wanted`, as `playing`
/// (the plug-in its instance is) takes it: a VST2's chunk as the state of
/// the VST3 standing in for it.
pub(crate) fn state_for(wanted: &PluginId, playing: &PluginId, bytes: Vec<u8>) -> plugin_host::State {
    match (wanted.format, playing.format) {
        (Format::Vst, Format::Vst3) => plugin_host::vst3_state(&bytes, &playing.id),
        _ => plugin_host::State(bytes),
    }
}

/// Hosted plug-in `id`, made with `state` (its own bytes, base64, as
/// `signal::Block::state` keeps them) loaded before it starts. A state
/// that isn't base64 (REAPER's text of a plug-in no host here reads) or
/// that the plug-in refuses leaves it as it was made.
fn hosted(id: PluginId, state: Option<&str>, hosting: &Hosting, making: Making) -> Result<Made, Unmade> {
    use base64::Engine as _;
    let host_error = |error| Unmade::Host { error };
    let host = &hosting.host;
    let bytes = state.and_then(|text| base64::engine::general_purpose::STANDARD.decode(text).ok());
    let (id, state) = found_or_stood_in(hosting, id, bytes).map_err(host_error)?;
    let instance = host.instantiate(id.clone()).map_err(host_error)?;
    // On a chain wider than a pair: the plug-in's layout that wide, when it has one.
    if making.channels > 2 {
        let _ = host.set_main_channels(instance, making.channels);
    }
    // A render's copy shares the live engine's host: its instances told
    // they render offline, as REAPER tells a plug-in when it renders. One
    // that can't be renders as it plays live.
    if making.rendering == effect_making::Rendering::Offline {
        let _ = host.set_offline(instance, true);
    }
    if let Some(state) = state
        && let Err(why) = host.load_state(instance, state)
    {
        tracing::warn!(plugin = %id, %why, "a plug-in refused its saved state: it starts at its defaults");
    }
    let started = host
        .execute(InstanceAction::Activate {
            instance,
            rate: making.rate.hz(),
            max_frames: making.max_frames,
        })
        .and_then(|()| host.execute(InstanceAction::StartProcessing { instance }))
        .and_then(|()| (hosting.sound)(instance, making.rate.hz() as f32, making.rendering));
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
        compressor_meters: None,
        feeds: None,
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
        chords: None,
        state: None,
        strike: None,
        instance: Some(instance),
    })
}
