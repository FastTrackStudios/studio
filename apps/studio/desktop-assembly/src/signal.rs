//! Signal's processing core as Studio has it: a signal chain built and
//! run (`signal-dsp`'s graph in `signal-engine`'s slot), the signal blocks
//! a slot holds alone, and a live rig's patches (`signal-engine`'s
//! patches). The [`effect_making::BuiltIns`] Studio gives the engine
//! (`effects`) makes `fts:signal`, `fts:gain`, `fts:drive` and a Signal fx
//! holding patches with these. Moved out of `studio-engine` (`effects.rs`,
//! `rig.rs`) as it was. `studio-engine`'s tests include this file
//! (`tests/studio_parts`).

use std::sync::Arc;

use effect_making::{EffectFeeds, LivePatches, Made, MakeBlock, Making, Values, slot_values};
use signal::{Chain, Patches, PatchesError};
use signal_engine::patches::{MadeBlock, PatchesControl, PatchesProcessor};

/// A chain's slot: its processor, its parameters set through the chain's
/// slot every time, and its blocks' levels.
fn chain_made((controller, processor, feeds): (signal_engine::SlotParameters, signal_engine::SignalChain, EffectFeeds)) -> Made {
    let controller = Arc::new(controller);
    let kept = Arc::clone(&controller);
    let most_latency = processor::Processor::latency(&processor);
    Made {
        compressor_meters: None,
        feeds: Some(feeds),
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
        chords: None,
        state: None,
        strike: None,
        instance: None,
    }
}

/// `preset` made as a slot's effect: built and installed in a signal
/// chain, its parameters numbered as the Signal plug-in exposes itself
/// (`signal_engine::with_slot`): its gains, bypass and macros, then every
/// block's.
///
/// # Errors
/// A block didn't build.
pub fn chain(preset: &Chain, making: Making) -> Result<Made, String> {
    signal_chain(preset, making).map(chain_made)
}

/// How many numbered parameters [`chain`]'s effect has, without building
/// it: the instance's own, then every block's. `None` when a block's aren't
/// known here (another kind, an algorithm this machine doesn't have).
pub fn numbered(preset: &Chain) -> Option<usize> {
    let blocks = preset.lanes.iter().flat_map(|layer| &layer.blocks);
    blocks
        .map(|block| match &block.kind {
            signal::BlockKind::Signal(name) => signal_dsp::blocks::parameter_ids(name, block.algorithm.as_deref()).map(|ids| ids.len()),
            signal::BlockKind::Plugin(_) => None,
        })
        .try_fold(signal_engine::HOST_PARAMETERS, |count, more| Some(count + more?))
}

/// What a chain's blocks load (a cabinet's impulse response, a capture):
/// the files their assets name, a path or a place in the Signal home (as a
/// window's list of files gives it), read from disk when the chain is built.
struct Files;

impl signal_dsp::SignalHost for Files {
    fn load_file(&self, asset: &signal::AssetRef) -> Result<Vec<u8>, signal_dsp::host::HostError> {
        let missing = signal_dsp::host::HostError::NotFound;
        let path = studio_utils::home::locate(&asset.path).map_err(|why| missing(why.to_string()))?;
        std::fs::read(path).map_err(|_| missing(asset.path.clone()))
    }
}

/// The levels into and out of each of `graph`'s blocks, what a cabinet does
/// to every frequency and what else a block shows of itself, as feeds of the
/// whole chain.
fn block_levels(graph: &signal_dsp::Graph) -> EffectFeeds {
    let (levels, responses, shown) = (graph.levels(), graph.responses(), graph.feeds());
    let feed = |id: &str, name: &str, db: [f32; 2]| (effect_making::block_feed(id, name), db.map(f64::from).to_vec());
    Arc::new(move || {
        let blocks = levels.iter().map(|(id, reader)| (id, reader.read()));
        blocks
            .flat_map(|(id, [into, out])| [feed(id, "input", into), feed(id, "output", out)])
            .chain(
                responses
                    .iter()
                    .map(|(id, response)| (effect_making::block_feed(id, "spectrum_response"), response.levels().to_vec())),
            )
            .chain(shown.iter().flat_map(|(id, feeds)| {
                let feeds = feeds().into_iter();
                feeds.map(move |(name, values)| (effect_making::block_feed(id, &name), values))
            }))
            .collect()
    })
}

/// `preset` built and installed in a signal chain on the engine, its
/// slot's parameters and its blocks' levels. Every block must build: one that doesn't is a
/// failure, not a quieter chain.
fn signal_chain(
    preset: &Chain,
    making: Making,
) -> Result<(signal_engine::SlotParameters, signal_engine::SignalChain, EffectFeeds), String> {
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
    let feeds = block_levels(&graph);
    let (parameters, chain) = signal_engine::with_slot(making.max_frames, graph);
    Ok((parameters, chain, feeds))
}

/// The patches of `patches` built for `making`, each block made by
/// `make_block` (the engine's registry, as a track's chain makes it).
///
/// # Errors
/// No patches, or a block that couldn't be built.
pub fn build(patches: &Patches, making: Making, make_block: MakeBlock) -> Result<(Arc<PatchesControl>, PatchesProcessor), PatchesError> {
    let rendering = making.rendering;
    let make: signal_engine::patches::MakeBlock = Arc::new(move |block: &signal::Block, made_for: signal_engine::patches::Making| {
        let Made {
            processor,
            parameters,
            most_latency,
            collect,
            ..
        } = make_block(
            block,
            Making {
                rate: made_for.rate,
                max_frames: made_for.max_frames,
                channels: 2,
                rendering,
            },
        )
        .map_err(|why| why.to_string())?;
        Ok(MadeBlock {
            processor,
            parameters,
            most_latency,
            collect,
        })
    });
    signal_engine::patches::build(
        patches,
        signal_engine::patches::Making {
            rate: making.rate,
            max_frames: making.max_frames,
        },
        make,
    )
}

/// [`build`], as the engine holds a live rig: its control, and the
/// processor for the graph.
///
/// # Errors
/// No patches, or a block that couldn't be built.
pub fn patches(patches: &Patches, making: Making, make_block: MakeBlock) -> Result<effect_making::MadePatches, PatchesError> {
    let (control, processor) = build(patches, making, make_block)?;
    Ok((Arc::new(Live(control)), Box::new(processor)))
}

/// A live rig's control, as the engine drives it.
struct Live(Arc<PatchesControl>);

impl LivePatches for Live {
    fn patches(&self) -> Vec<String> {
        self.0.patches()
    }
    fn play(&self, id: &str) -> bool {
        self.0.play(id)
    }
    fn play_at(&self, at: usize) -> bool {
        self.0.play_at(at)
    }
    fn playing(&self) -> String {
        self.0.playing()
    }
    fn set(&self, patch: &str, block: &str, parameter: &str, value: f64) -> bool {
        self.0.set(patch, block, parameter, value)
    }
    fn bypass(&self, patch: &str, block: &str, bypass: bool) -> bool {
        self.0.bypass(patch, block, bypass)
    }
    fn bypassed(&self, patch: &str, block: &str) -> Option<bool> {
        self.0.bypassed(patch, block)
    }
    fn set_notes(&self, patch: &str, layer: &str, notes: &signal::Notes) -> Result<(), PatchesError> {
        self.0.set_notes(patch, layer, notes)
    }
    fn take_peak(&self) -> f32 {
        self.0.take_peak()
    }
    fn latency(&self) -> u32 {
        self.0.latency()
    }
    fn holds_back(&self) -> u32 {
        self.0.holds_back()
    }
    fn line_up(&self, on: bool) {
        self.0.line_up(on);
    }
    fn now(&self) -> Option<Patches> {
        Some(self.0.now())
    }
    fn blocks(&self) -> u64 {
        self.0.blocks()
    }
    fn mute_input(&self, muted: bool) {
        self.0.mute_input(muted);
    }
    fn heard(&self) -> Vec<f32> {
        self.0.heard()
    }
    fn has_stale(&self) -> bool {
        self.0.has_stale()
    }
    fn freshen(&self) {
        self.0.freshen();
    }
    fn replace_patch(&self, id: &str, chain: &Chain) -> Result<(), PatchesError> {
        self.0.replace_patch(id, chain)
    }
    fn panic(&self, patches: &[(String, Chain)]) -> Result<(), PatchesError> {
        self.0.panic(patches)
    }
}
