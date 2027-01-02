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

mod vocabulary;

pub use vocabulary::{Holds, Vocabulary};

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
    /// True when this instance can start on a control worker. Desktop
    /// checks the router's actual placement, including host extensions.
    #[allow(clippy::type_complexity)]
    pub prepare_apart: Option<Arc<dyn Fn(&plugin_host::PluginId) -> bool + Send + Sync>>,
    /// Rebuild the CLAP and VST3 catalogues after search folders change.
    #[allow(clippy::type_complexity)]
    pub rescan: Option<Arc<dyn Fn(Vec<PathBuf>, Option<PathBuf>) -> plugin_host::ScanReport + Send + Sync>>,
    pub host: PluginHostRef,
    /// An instance's sound at a rate, for an engine that renders so: a
    /// render's copy of the song shares its live engine's host and still
    /// waits for every block.
    #[allow(clippy::type_complexity)]
    pub sound: Box<dyn Fn(InstanceId, f32, Rendering) -> Result<Box<dyn Processor>, PluginError> + Send + Sync>,
    pub reloading: Option<plugin_host::ReloadingRef>,
    /// Giving each instance its track's timeline, and reading its claim of
    /// their playback, when the host can (`host-timeline/1`).
    pub feed: Option<plugin_host::TimelineFeedRef>,
    /// How its plug-ins are being found, when that goes on in the
    /// background (a VST3 scan): `None`, they're all known from the start.
    pub catalog: Option<Arc<dyn plugin_host::PluginCatalog>>,
    /// Blocks its sandbox passed dry because a plug-in's process answered
    /// after the block's deadline, all told: `None`, nothing runs in a
    /// sandbox. What a person hearing a dropout (or a real-time test) is
    /// told.
    pub late_answers: Option<Arc<dyn Fn() -> u64 + Send + Sync>>,
    /// Per-instance first missed offline block, never the live host's total.
    #[allow(clippy::type_complexity)]
    pub offline_failure: Option<Arc<dyn Fn(InstanceId) -> Option<Arc<core::sync::atomic::AtomicU64>> + Send + Sync>>,
}

/// How the engine renders: to a device, against its clock, or offline (an
/// export, a test), as fast as it can. A plug-in in a sandbox is waited for
/// only so long live; offline every block waits for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rendering {
    Live,
    Offline,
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

impl Unmade {
    /// Unmade only because its plug-in isn't found yet: the scan may still
    /// find it.
    pub fn is_scanning(&self) -> bool {
        matches!(
            self,
            Unmade::Host {
                error: PluginError::Scanning { .. }
            } | Unmade::NotAnEffectId {
                error: PluginError::Scanning { .. }
            }
        )
    }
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

/// Read on the screen clock, outside the audio callback.
pub type CompressorMeters = Box<dyn Fn() -> comp::MeterReadings + Send + Sync>;

/// What an effect's panel draws of it while it plays, by the names its
/// schema gives them (`spectrum`, `band_gain_3`), read on the screen clock.
/// The effect measures only while this is being read. Shared, so the engine
/// lets go of its mix before reading: one may take a while to work out.
///
/// A whole chain run as one effect (parallel lanes) says each of its
/// blocks', named [`block_feed`].
pub type EffectFeeds = std::sync::Arc<dyn Fn() -> Vec<(String, Vec<f64>)> + Send + Sync>;

/// The name block `id` of a whole chain has its feed `name` under.
#[must_use]
pub fn block_feed(id: &str, name: &str) -> String {
    format!("{id}/{name}")
}

/// Gives an effect the song's chords, in the order of their starts, from the
/// timeline's beginning. `false` is that it can't take them now: they're
/// given again.
pub type TakeChords = Box<dyn Fn(Vec<pitch_correction::ChordSpan>) -> bool + Send + Sync>;

/// Gives an effect its block's new state while it plays, instead of making it
/// again.
///
/// It is called only when the state differs from the last one given (the
/// caller compares). `true`: taken, though it may still be loading: the last
/// state taken wins, also over a load that began earlier and ends later, and
/// what couldn't be loaded is said by whoever loads it, while the rest plays.
/// `false`: this can't be followed, and nothing has changed: the effect is
/// made again. For [`Rendering::Offline`] it is loaded before this returns.
///
/// What the new state keeps of the old plays on; how the rest ends is the
/// effect's own affair. Its latency may be another afterwards: its
/// [`Parameters`] say it.
pub type TakeState = Box<dyn Fn(Option<&str>) -> bool + Send + Sync>;

/// Strikes a key of an instrument by hand (key, velocity), as its window
/// does: it sounds where the instrument does, with the sounds of the last
/// state it took, once those are loaded, and is let go of by itself. What
/// it is given is called when the strike is on its way to the processor,
/// which may be asleep. Never waits.
pub type Strike = Box<dyn Fn(u8, u8, Box<dyn FnOnce() + Send>) + Send + Sync>;

/// A slot's effect, made: the processor for the graph, and what follows the
/// slot's parameter values into it.
pub struct Made {
    pub compressor_meters: Option<CompressorMeters>,
    pub feeds: Option<EffectFeeds>,
    pub processor: Box<dyn Processor>,
    pub parameters: Parameters,
    /// The most latency the effect can have, for its slot's dry line.
    pub most_latency: u32,
    pub collect: Collect,
    /// What takes the song's chords, for an effect that follows them.
    pub chords: Option<TakeChords>,
    /// What takes another state of its block; `None`: it is made again.
    pub state: Option<TakeState>,
    /// What strikes its keys by hand, for an instrument whose window can.
    pub strike: Option<Strike>,
    /// The hosted instance, to release when the slot goes.
    pub instance: Option<InstanceId>,
}

/// What the engine makes effects for.
#[derive(Clone, Copy)]
pub struct Making {
    pub rate: SampleRate,
    pub max_frames: u32,
    /// The channels of the chain it plays on: a hosted plug-in runs with a
    /// main that wide when it has such a layout, as REAPER runs one. 2 on a
    /// stereo chain.
    pub channels: u16,
    /// How the engine they play in renders.
    pub rendering: Rendering,
}

/// A block's numbered values as an engine's controller takes them:
/// (number, position).
pub fn slot_values(values: &Values) -> impl Iterator<Item = (u32, Normalized)> + '_ {
    values
        .iter()
        .filter_map(|(key, value)| Some((project_graph::effects::numbered(key)?, Normalized::new(*value))))
}

/// Playback scheduling and live input are independent when Buffer Guard
/// is off. The engine updates these on the controller, never in process.
#[derive(Default)]
pub struct SamplerPlacement {
    pub ahead: Arc<std::sync::atomic::AtomicBool>,
    live: std::sync::atomic::AtomicBool,
    changes: std::sync::Mutex<Option<std::sync::mpsc::SyncSender<()>>>,
}

impl SamplerPlacement {
    pub fn set_live(&self, live: bool) {
        if self.live.swap(live, std::sync::atomic::Ordering::AcqRel) != live
            && let Some(send) = &*self.changes.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            // A pending notification already covers the latest value.
            let _ = send.try_send(());
        }
    }

    pub fn live(&self) -> bool {
        self.live.load(std::sync::atomic::Ordering::Acquire)
    }

    /// One listener: the next one takes its place, and ends the one
    /// before. Subscribe before reading the initial state.
    pub fn subscribe(&self) -> std::sync::mpsc::Receiver<()> {
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        *self.changes.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(send);
        receive
    }
}

/// One block's parameter in a chain that is one slot's effect.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainParameter {
    /// Its number in the slot.
    pub number: u32,
    /// Its block's id.
    pub block: String,
    pub parameter: parameters::Parameter,
}

/// The built-in effects an app has, and its plug-in host: what the
/// engine's registry asks, by a built-in's name (`reverb` for
/// `fts:reverb`). The signal chain (`fts:signal`) and the signal blocks
/// that stand alone are the engine's own, never asked here.
pub trait BuiltIns: Send + Sync {
    /// An instrument played from sound packs (the graph's `sampled`)
    /// follows the same partition as its MIDI input. A track
    /// can change sides without rebuilding or resetting the instrument.
    fn for_sampler(&self, _placement: Arc<SamplerPlacement>) -> Option<BuiltInsRef> {
        None
    }

    /// A separate factory for exports when built-ins offer offline quality.
    fn offline(&self) -> Option<BuiltInsRef> {
        None
    }

    /// Every built-in this makes.
    fn names(&self) -> Vec<&'static str>;

    /// Built-in `name`'s parameters, its contract's list (a parameter's
    /// place is its number on the block); `None` for one this doesn't make.
    fn parameters(&self, name: &str) -> Option<Arc<Vec<parameters::Parameter>>>;

    /// What built-in `name` takes in; `None` for one this doesn't make
    /// (another built-in: the host's to describe, if one runs).
    fn takes(&self, name: &str) -> Option<Takes>;

    /// Every block Signal's own chain makes (`cab`, `level`, …): what a
    /// chain that isn't plain, and a block in a chain of it alone, can hold
    /// beside [`names`](Self::names).
    fn chain_names(&self) -> Vec<&'static str>;

    /// The parameters Signal's chain has for its block `name` on
    /// `algorithm` (`None`: its default); `None` for a block or an
    /// algorithm it doesn't have.
    fn chain_parameters(&self, name: &str, algorithm: Option<&str>) -> Option<Vec<&'static str>>;

    /// How many numbered parameters `chain` has as a slot's effect
    /// ([`chain`](Self::chain)): the instance's own, then every block's.
    /// `None` when it holds a block whose parameters aren't known here.
    fn chain_numbered(&self, chain: &signal::Chain) -> Option<usize>;

    /// The parameters of `chain`'s blocks as it numbers them when it's one
    /// slot's effect ([`chain`](Self::chain)): each with its number and its
    /// block's id, described as that chain takes it. Empty where
    /// [`chain_numbered`](Self::chain_numbered) says `None`, and in an app
    /// without Signal.
    fn chain_listed(&self, chain: &signal::Chain) -> Vec<ChainParameter> {
        let _ = chain;
        Vec::new()
    }

    /// Whether Signal's chain reads `key` on its block `name` as a
    /// parameter's old name (`band.1.gain` on an EQ).
    fn reads_old(&self, name: &str, algorithm: Option<&str>, key: &str) -> bool;

    /// Whether built-in `name` puts out MIDI (a `midi` output, part of its
    /// track's MIDI).
    fn midi_out(&self, name: &str) -> bool;

    /// Whether built-in `name` has a `key` input (a sidechain).
    fn key_in(&self, name: &str) -> bool;

    /// Make built-in `name` for `block`: [`Unmade::NoSuchBuiltIn`] for one
    /// this doesn't make.
    fn make(&self, name: &str, block: &signal::Block, making: Making) -> Result<Made, Unmade>;

    /// A plug-in host over `folders` (the app's `plugin_folders`), if this
    /// app hosts plug-ins, for an engine that renders `rendering`.
    fn host(&self, folders: Vec<PathBuf>, rendering: Rendering) -> Option<Hosting>;

    /// A signal chain made as a slot's effect (`fts:signal`, and a signal
    /// block or a built-in its processor can't take, in a chain of it alone).
    ///
    /// # Errors
    /// A block didn't build, or this app has no Signal: why, in words.
    fn chain(&self, chain: &signal::Chain, making: Making) -> Result<Made, String>;

    /// A live rig's patches made, each block by `make_block`: its control,
    /// and the processor for the graph.
    ///
    /// # Errors
    /// No patches, a block that didn't build, or no Signal in this app.
    fn patches(&self, patches: &signal::Patches, making: Making, make_block: MakeBlock) -> Result<MadePatches, signal::PatchesError>;
}

/// Makes one block of a patch as a track's chain makes it: the engine's
/// registry, handed to the app's [`BuiltIns::patches`].
pub type MakeBlock = Arc<dyn Fn(&signal::Block, Making) -> Result<Made, Unmade> + Send + Sync>;

/// A Signal fx's running patches (a live rig), as the engine and a screen
/// drive them: which plays, a value or a bypass on a block, a patch built
/// again, the input muted, what it hears.
pub trait LivePatches: Send + Sync {
    fn patches(&self) -> Vec<String>;
    fn play(&self, id: &str) -> bool;
    fn play_at(&self, at: usize) -> bool;
    fn playing(&self) -> String;
    fn set(&self, patch: &str, block: &str, parameter: &str, value: f64) -> bool;
    fn bypass(&self, patch: &str, block: &str, bypass: bool) -> bool;
    fn bypassed(&self, patch: &str, block: &str) -> Option<bool>;
    /// Which notes layer `layer` of patch `patch` plays from here on, with
    /// nothing built and nothing cut: a held key sounds until it's released.
    ///
    /// # Errors
    /// No such patch or layer, notes no layer can play, or the audio side
    /// hasn't taken the last changes ([`signal::PatchesError::Busy`]).
    fn set_notes(&self, patch: &str, layer: &str, notes: &signal::Notes) -> Result<(), signal::PatchesError>;
    fn take_peak(&self) -> f32;
    /// How late the patch playing is behind the instrument, frames; 0 while
    /// it's lined up ([`line_up`](Self::line_up)): the graph says it then.
    fn latency(&self) -> u32;
    /// The most any of its patches holds the sound back, frames: how long
    /// the graph waits for it while it's lined up.
    fn holds_back(&self) -> u32 {
        0
    }
    /// Keep a part recorded through it in time with the tracks beside it
    /// (`on`), every patch as late as the slowest; or play each as soon as
    /// it can, for somebody playing live.
    fn line_up(&self, _on: bool) {}
    /// The patches as they are now, values and bypasses as last set, and
    /// the one playing. `None`: it doesn't say.
    fn now(&self) -> Option<signal::Patches> {
        None
    }
    /// How many blocks the audio side has run (a soak's heartbeat).
    fn blocks(&self) -> u64;
    fn mute_input(&self, muted: bool);
    fn heard(&self) -> Vec<f32>;
    /// Whether a patch was cut off with sound still ringing in it, which
    /// [`freshen`](Self::freshen) builds again.
    fn has_stale(&self) -> bool {
        false
    }
    /// Those patches built again with nothing in them, so the next time one
    /// is picked it doesn't play what rang in it songs ago. Builds: off the
    /// audio thread, and off the window's.
    fn freshen(&self) {}
    /// Patch `id` built again from `chain` and swapped in with the fade.
    ///
    /// # Errors
    /// It didn't build, or the audio side hasn't taken the last swap ([`signal::PatchesError::Busy`]).
    fn replace_patch(&self, id: &str, chain: &signal::Chain) -> Result<(), signal::PatchesError>;
    /// Everything sounding cut off, tails too, and `patches` built again
    /// with nothing in them.
    ///
    /// # Errors
    /// As [`replace_patch`](Self::replace_patch), the first; the rest are built all the same.
    fn panic(&self, patches: &[(String, signal::Chain)]) -> Result<(), signal::PatchesError> {
        patches
            .iter()
            .map(|(id, chain)| self.replace_patch(id, chain))
            .fold(Ok(()), Result::and)
    }
}

/// A live rig's patches made: their control, and the processor for the graph.
pub type MadePatches = (Arc<dyn LivePatches>, Box<dyn Processor>);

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
    fn chain_names(&self) -> Vec<&'static str> {
        Vec::new()
    }
    fn chain_parameters(&self, _: &str, _: Option<&str>) -> Option<Vec<&'static str>> {
        None
    }
    fn chain_numbered(&self, _: &signal::Chain) -> Option<usize> {
        None
    }
    fn reads_old(&self, _: &str, _: Option<&str>, _: &str) -> bool {
        false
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
    fn host(&self, _: Vec<PathBuf>, _: Rendering) -> Option<Hosting> {
        None
    }
    fn chain(&self, _: &signal::Chain, _: Making) -> Result<Made, String> {
        Err(NO_SIGNAL.into())
    }
    fn patches(&self, _: &signal::Patches, _: Making, _: MakeBlock) -> Result<MadePatches, signal::PatchesError> {
        Err(signal::PatchesError::Unbuilt {
            patch: String::new(),
            block: String::new(),
            why: NO_SIGNAL.into(),
        })
    }
}

/// Why a signal chain wasn't made in an app with no Signal.
pub const NO_SIGNAL: &str = "this app doesn't have Signal";

#[test]
fn a_loader_sees_the_last_arm_change_even_while_busy() {
    let slot = SamplerPlacement::default();
    let changes = slot.subscribe();
    slot.set_live(true);
    slot.set_live(false);
    assert!(changes.try_recv().is_ok());
    assert!(!slot.live());
    slot.set_live(true);
    assert!(changes.try_recv().is_ok());
    assert!(slot.live());
    drop(slot);
    assert_eq!(changes.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected));
}
