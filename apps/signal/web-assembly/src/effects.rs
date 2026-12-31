//! The registry's browser half: which processor a rig's block runs, made
//! as `studio-engine`'s registry makes it (`apps/studio/engine-assembly/src/effects.rs`,
//! ported as it is), less what a browser hasn't:
//!
//! - **files on disk.** A capture (`nam`), an amp-sim rig's amp and cabinet,
//!   and a chain's assets (a cab's IR, a sample) come from [`Assets`]: the
//!   bytes the page fetched (from Drive) before it loaded the rig, by the
//!   path the block names.
//! - **plug-in hosting** (CLAP, VST3, AU): none in a browser.
//! - **the sampler and the guide**: their recordings are folders on disk.
//!   The synth is made here: a layer's block that plays its keys.
//! - **mic-modeling**: its models are private files in a folder (`$FTS_MIC_MODELS`).
//!
//! What it can't make it says, and the rig refuses to load naming it, as
//! the native one does; a capture whose bytes the page didn't hand over
//! passes its sound through (as a capture not on a machine does natively).
//! `tests/null.rs` holds every block here to the native registry's sound.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
};

use note_effects::NoteEffect;
use parameters::Normalized;
use processor::Processor;
use signal::Block;
use signal_engine::patches::{MadeBlock, MakeBlock, Making, Values};

/// The signal blocks a slot can hold on their own (studio-engine's `BLOCKS`).
pub const BLOCKS: &[&str] = &["gain", "drive"];

/// The engines a browser makes: studio-engine's `ENGINES` less `mic-modeling`.
pub const ENGINES: &[&str] = &[
    "reverb",
    "delay",
    "eq",
    "comp",
    "de-esser",
    "gate",
    "bass-channel",
    "limiter",
    "saturation",
    "modulation",
    "pitch",
    "unison",
    "pitch-correction",
    "transient",
    "bass-enhancer",
    "drum-trigger",
    "nam",
    "amp-sim",
];

/// The MIDI effects a browser makes: all of them. They play no sound, they
/// change the keys their layer's instruments get.
#[must_use]
pub fn note_effects() -> Vec<&'static str> {
    NoteEffect::ALL.map(NoteEffect::name).to_vec()
}

/// The instruments a browser makes: each plays its layer's keys, and its
/// sound joins what comes to it.
pub const INSTRUMENTS: &[&str] = &["synth"];

/// The files a rig's blocks name, as the page fetched them: by the path a
/// block names (a capture's `.nam` in its state, an asset's path).
#[derive(Default)]
pub struct Assets {
    files: Mutex<BTreeMap<String, Arc<[u8]>>>,
}

impl Assets {
    /// Keep `bytes` as the file at `path`.
    pub fn insert(&self, path: impl Into<String>, bytes: impl Into<Arc<[u8]>>) {
        self.files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.into(), bytes.into());
    }

    /// The file at `path`, if the page handed it over.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<Arc<[u8]>> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner).get(path).cloned()
    }

    /// Forget every file (a rig unloaded).
    pub fn clear(&self) {
        self.files.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// Every file a rig of `patches` needs, by path: what the page must
    /// fetch before it loads it.
    #[must_use]
    pub fn wanted(patches: &signal::Patches) -> Vec<String> {
        let mut paths = Vec::new();
        for block in patches
            .patches
            .iter()
            .flat_map(|(_, chain)| chain.lanes.iter().flat_map(|lane| &lane.blocks))
        {
            paths.extend(files_of(block));
        }
        paths.sort();
        paths.dedup();
        paths
    }
}

/// The files `block` names.
fn files_of(block: &Block) -> Vec<String> {
    let mut paths: Vec<String> = block.asset.iter().map(|asset| asset.path.clone()).collect();
    match &block.kind {
        signal::BlockKind::Signal(kind) if kind == "nam" => paths.extend(block.state.clone().filter(|path| !path.is_empty())),
        signal::BlockKind::Signal(kind) if kind == "bass-channel" => {
            if let Ok(files) = bass_channel_engine::paths(block.state.as_deref()) {
                paths.extend(files.into_iter().flatten());
            }
        }
        signal::BlockKind::Signal(kind) if kind == "amp-sim" => {
            if let Some(rig) = block
                .state
                .as_deref()
                .and_then(|text| serde_json::from_str::<amp_sim::Rig>(text).ok())
            {
                paths.extend(Some(rig.amp).filter(|path| !path.is_empty()));
                paths.extend(rig.cab);
            }
        }
        _ => {}
    }
    paths
}

/// The registry as a patch makes its blocks, its files from `assets`: one
/// whose file (a capture, a cab, an amp's rig) wasn't handed over or can't
/// be read passes its input through, so the rest of the rig still plays
/// (studio-engine's `rig::make_block`).
#[must_use]
pub fn make_block(assets: Arc<Assets>) -> MakeBlock {
    Arc::new(move |block: &Block, making: Making| match make(block, &assets, making) {
        Ok(made) => Ok(made),
        Err(_) if misses_its_file(block) => Ok(MadeBlock {
            processor: Box::new(effect_slot::Unavailable::new(true, false)),
            parameters: Box::new(|_: &Values| None),
            most_latency: 0,
            collect: Box::new(|| {}),
        }),
        Err(why) => Err(why),
    })
}

/// Whether `block`, which can't be made, plays from a file: a missing or
/// damaged one is no reason for the rest of the rig to be silent. A NAM
/// block is one with no file picked, too.
fn misses_its_file(block: &Block) -> bool {
    block.kind == signal::BlockKind::Signal("nam".into()) || !files_of(block).is_empty()
}

/// Make `block`, or say why not: by its processor, its named values put at
/// their numbers; or in a chain of it alone.
///
/// # Errors
///
/// Why it can't be made here.
pub fn make(block: &Block, assets: &Assets, making: Making) -> Result<MadeBlock, String> {
    if !by_its_processor(block) {
        return signal_chain(&chain_of_one(block), assets, making);
    }
    let id = block.kind.processor();
    if id.format != plugin_host::Format::BuiltIn {
        return Err(format!("{id} is a plug-in: a browser hosts none"));
    }
    let made = built_in(&id.id, block, assets, making)?;
    let Some(contract) = parameters_of(block) else { return Ok(made) };
    let set = made.parameters;
    Ok(MadeBlock {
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

/// A built-in's parameters, its contract's list (`signal-rig-link`'s, so
/// a screen on the page has the same without this module).
#[must_use]
pub fn parameters_of(block: &Block) -> Option<Vec<parameters::Parameter>> {
    signal_rig_link::builtin_parameters(block)
}

/// A block's numbered values as an engine's controller takes them.
fn slot_values(values: &Values) -> impl Iterator<Item = (u32, Normalized)> + '_ {
    values
        .iter()
        .filter_map(|(key, value)| Some((numbered(key)?, Normalized::new(*value))))
}

/// The parameter number `key` is, when it's a plain number
/// (`project_graph::effects::numbered`'s rule, kept here so a rig needs
/// no project graph: the desktop Signal builds this file too).
fn numbered(key: &str) -> Option<u32> {
    key.parse::<u32>().ok().filter(|n| n.to_string() == key)
}

/// Where value `key` goes in `contract`: its number and position.
fn place(contract: &[parameters::Parameter], key: &str, value: f64) -> Option<(u32, f64)> {
    if let Some(number) = numbered(key) {
        return Some((number, value));
    }
    let at = contract.iter().position(|parameter| signal::parameter_key(&parameter.id) == key)?;
    Some((u32::try_from(at).ok()?, contract[at].normalize(value).get()))
}

/// Whether `block` is run by its processor (studio-engine's rule): nothing
/// but a processor and values its contract takes. The module it's drawn in
/// says nothing of how it sounds.
#[must_use]
pub fn by_its_processor(block: &Block) -> bool {
    let plain = block.algorithm.is_none()
        && block.key.is_none()
        && block.asset.is_none()
        && block.requires.is_none()
        && block.fallback.is_none()
        && block.analysis.is_none();
    let contract = parameters_of(block);
    let id = block.kind.processor();
    let in_a_chain = signal_dsp::blocks::parameter_ids(&id.id, None).is_some();
    // Only Signal's chain makes it (a cabinet), with a file or without.
    if contract.is_none() && in_a_chain && id.format == plugin_host::Format::BuiltIn && !BLOCKS.contains(&id.id.as_str()) {
        return false;
    }
    // Signal's chain has no such block: a name its contract hasn't is left
    // out, and it plays with the rest of its values.
    let only_here = contract.is_some() && !in_a_chain;
    let contract: &[parameters::Parameter] = contract.as_deref().unwrap_or(&[]);
    plain && block.params.keys().all(|key| only_here || place(contract, key, 0.0).is_some())
}

/// A chain of `block` alone.
fn chain_of_one(block: &Block) -> signal::Chain {
    let mut alone = block.clone();
    (alone.bypass, alone.unloaded, alone.wet) = (false, false, 1.0);
    signal::Chain::serial(block.id.clone(), vec![alone])
}

/// A chain of one signal block, `name`, at its defaults.
fn one_block(name: &str) -> signal::Chain {
    signal::Chain {
        name: name.into(),
        inputs: 2,
        outputs: 2,
        lanes: vec![signal::Layer {
            name: "Main".into(),
            input: vec![0, 1],
            output: 0,
            blocks: vec![Block::signal(name, name)],
            ..signal::Layer::default()
        }],
        macros: Vec::new(),
        bypass: false,
        macro_set: Default::default(),
    }
}

/// Whether an engine took the values it was sent.
trait Taken {
    fn taken(self) -> bool;
}

impl Taken for () {
    fn taken(self) -> bool {
        true
    }
}

impl<E> Taken for Result<(), E> {
    fn taken(self) -> bool {
        self.is_ok()
    }
}

/// An engine's `(controller, processor)` pair as a block: every value set
/// through the controller at once; `collect` frees what came back.
macro_rules! made {
    ($pair:expr) => {{
        let (controller, processor) = $pair;
        return Ok(MadeBlock {
            processor: Box::new(processor),
            parameters: Box::new(move |values: &Values| {
                #[allow(clippy::let_unit_value)]
                let _ = controller.set_all(slot_values(values));
                None
            }),
            most_latency: 0,
            collect: Box::new(|| {}),
        });
    }};
    ($pair:expr, collect) => {{
        let (controller, processor) = $pair;
        let controller = Arc::new(controller);
        let kept = Arc::clone(&controller);
        // Values it had no room for (it isn't played, so nothing it was sent
        // before comes back): sent again once there is, the last ones only.
        let refused = Arc::new(Mutex::new(None::<Vec<(u32, Normalized)>>));
        let again = Arc::clone(&refused);
        return Ok(MadeBlock {
            processor: Box::new(processor),
            parameters: Box::new(move |values: &Values| {
                controller.collect();
                let mut refused = refused.lock().unwrap_or_else(PoisonError::into_inner);
                let values: Vec<(u32, Normalized)> = slot_values(values).collect();
                *refused = (!controller.set_all(values.iter().copied()).taken()).then_some(values);
                None
            }),
            most_latency: 0,
            collect: Box::new(move || {
                kept.collect();
                let mut refused = again.lock().unwrap_or_else(PoisonError::into_inner);
                let taken = refused.as_ref().is_some_and(|values| kept.set_all(values.iter().copied()).taken());
                if taken {
                    *refused = None;
                }
            }),
        });
    }};
}

fn built_in(name: &str, block: &Block, assets: &Assets, making: Making) -> Result<MadeBlock, String> {
    let Making { rate, max_frames } = making;
    let file = |path: &str| assets.get(path).ok_or_else(|| format!("{path} wasn't fetched"));
    if let Some(effect) = NoteEffect::named(name) {
        made!(note_effects_engine::NoteEffects::new(effect, rate));
    }
    match name {
        "reverb" => made!(reverb_engine::Reverb::new(rate, max_frames), collect),
        "delay" => made!(delay_engine::Delay::new(rate, max_frames), collect),
        "eq" => made!(eq_engine::Eq::new(rate, max_frames)),
        "comp" => made!(comp_engine::Comp::new(rate, max_frames)),
        "de-esser" => made!(deesser_engine::Deesser::new(rate)),
        "gate" => made!(gate_engine::Gate::new(rate)),
        "bass-channel" => {
            let paths = bass_channel_engine::paths(block.state.as_deref())?;
            let (a, b) = (
                paths[0].as_deref().map(file).transpose()?,
                paths[1].as_deref().map(file).transpose()?,
            );
            made!(bass_channel_engine::BassChannel::with_state(
                rate,
                [a.as_deref(), b.as_deref()],
                block.state.as_deref()
            )?)
        }
        "limiter" => made!(limiter_engine::Limiter::new(rate, max_frames)),
        "saturation" => made!(saturation_engine::Saturation::new(rate, max_frames)),
        "modulation" => made!(modulation_engine::Modulation::new(rate, max_frames), collect),
        "pitch" => made!(pitch_engine::Pitch::new(rate, max_frames), collect),
        "unison" => made!(unison_engine::Unison::new(rate, max_frames)),
        "pitch-correction" => made!(pitch_correction_engine::PitchCorrection::new(rate)),
        "transient" => made!(transient_engine::Transient::new(rate)),
        "bass-enhancer" => made!(bass_enhancer_engine::BassEnhancer::new(rate)),
        "drum-trigger" => made!(drum_trigger_engine::Trigger::new(rate, max_frames), collect),
        "nam" => {
            let (controller, processor) = nam_engine::NeuralAmp::new(rate, max_frames);
            // None chosen yet: its sound goes through it.
            if let Some(capture) = block.state.as_deref().filter(|path| !path.is_empty()) {
                controller.load_bytes(&file(capture)?, capture).map_err(|why| why.to_string())?;
            }
            made!((controller, processor), collect)
        }
        "amp-sim" => {
            let rig: Option<amp_sim::Rig> = block
                .state
                .as_deref()
                .map(serde_json::from_str)
                .transpose()
                .map_err(|why| why.to_string())?;
            let (controller, processor) = amp_sim_engine::AmpSim::new(rate, max_frames);
            // No amp chosen yet: its sound goes through it.
            if let Some(amp_sim::Rig { amp, cab }) = rig.filter(|rig| !rig.amp.is_empty()) {
                let amp_bytes = file(&amp)?;
                let cab_bytes = cab.as_deref().map(file).transpose()?;
                let models = amp_sim_engine::Models::from_bytes(
                    (&amp_bytes, &amp),
                    cab.as_deref().zip(cab_bytes.as_deref()).map(|(name, bytes)| (bytes, name)),
                    rate,
                    max_frames,
                )
                .map_err(|why| why.to_string())?;
                controller.play(models).map_err(|why| why.to_string())?;
            }
            made!((controller, processor), collect)
        }
        "synth" => {
            let (controller, processor) = synth_engine::Synth::new(max_frames, rate.hz() as f32);
            controller
                .play(Box::new(synth_dsp::NativeOscillator::new(rate.hz())))
                .map_err(|_| "its generator wasn't taken")?;
            made!((controller, processor), collect)
        }
        "signal" => {
            let text = block.state.as_deref().ok_or("its state holds no chain")?;
            let chain: signal::Chain = serde_json::from_str(text).map_err(|why| why.to_string())?;
            signal_chain(&chain, assets, making)
        }
        block if BLOCKS.contains(&block) => signal_chain(&one_block(block), assets, making),
        "mic-modeling" => Err("mic-modeling's models are private files: not in a browser".into()),
        "sampler" | "guide" => Err(format!("{name}'s recordings are a folder on disk: a rig can't hold it yet")),
        other => Err(format!("there's no built-in effect fts:{other}")),
    }
}

/// A chain's assets, from the page's files.
struct Files<'a>(&'a Assets);

impl signal_dsp::SignalHost for Files<'_> {
    fn load_file(&self, asset: &signal::AssetRef) -> Result<Vec<u8>, signal_dsp::host::HostError> {
        self.0
            .get(&asset.path)
            .map(|bytes| bytes.to_vec())
            .ok_or_else(|| signal_dsp::host::HostError::NotFound(asset.path.clone()))
    }
}

/// `chain` built and run by signal-engine (studio-engine's `signal_chain`).
fn signal_chain(chain: &signal::Chain, assets: &Assets, making: Making) -> Result<MadeBlock, String> {
    let factories: [&dyn signal_dsp::BlockFactory; 1] = [&signal_dsp::BuiltinFactory];
    let host = Files(assets);
    let options = signal_dsp::BuildOptions {
        sample_rate: making.rate.hz() as f32,
        max_block: making.max_frames as usize,
        port: None,
        factories: &factories,
        host: &host,
    };
    let (graph, report) = signal_dsp::graph::build(chain, &options);
    if !report.all_active() {
        return Err(format!("{:?}", report.blocks));
    }
    made!(signal_engine::with_slot(making.max_frames, graph), collect)
}

/// The processor an unmade block leaves: its sound through.
#[must_use]
pub fn passthrough() -> Box<dyn Processor> {
    Box::new(effect_slot::Unavailable::new(true, false))
}
