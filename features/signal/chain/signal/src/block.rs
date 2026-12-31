//! A block: one processor in a chain, and how it is set.
//!
//! A block names its processor ([`BlockKind`]) and holds what a preset
//! keeps for it: the algorithm it runs, its parameter values by id, the
//! file it needs, a hosted plug-in's own state, whether it is bypassed,
//! where it must run and what runs instead elsewhere, its mix phase and
//! module, and an offline block's analysis.
//!
//! **Which processor** is the same id everywhere: [`BlockKind::processor`]
//! is a [`plugin_host::PluginId`], whose text (`fts:eq`,
//! `clap:com.valhalla.supermassive`) is an `fx_chain::EffectId`. Signal's
//! own blocks are the built-in format (`fts:`); every other format is a
//! plug-in the host loads.
//!
//! Moved from `signal-dsp` (`state.rs`'s `BlockSpec`, `block.rs`'s
//! `BlockKind`, `PluginRef` and `PluginFormat`, `host.rs`'s `AssetRef`).
//! Serialized names are unchanged; the fields added since (`name`,
//! `module`, `wet`, `unloaded`) are left out when they hold their
//! defaults, so a block written before reads the same and writes the same.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

use parameter_modulation::Route;
use parameters::{Normalized, Parameter, ParameterId};
use plugin_host::{Format, PluginId};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::address::parameter_key;
use crate::chain::Phase;
use crate::delay_times::Since;
use crate::offline::Analysis;
use crate::platform::{Platform, Platforms};

/// A file a block needs (a NAM capture, a cab IR, a sample): what a preset
/// stores, and what the host resolves. Captures are private, so a preset
/// only ever names them.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct AssetRef {
    /// A path, or a host-defined reference (`rig-library:guitar/models/…`).
    pub path: String,
    /// The content hash, when the preset knows it: lets a host find the same
    /// file under another path, and refuse a different one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blake3: Option<String>,
}

impl AssetRef {
    #[must_use]
    pub fn path(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            blake3: None,
        }
    }
}

/// Signal's own instruments, by name.
pub const INSTRUMENTS: &[&str] = &["synth", "sampler", "guide"];

/// What a block is.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum BlockKind {
    /// One of Signal's own, by name (`eq`, `comp`, `nam`, `cab`, …),
    /// compiled in unless overridden by its CLAP.
    Signal(String),
    /// A third-party plugin.
    Plugin(PluginRef),
}

impl BlockKind {
    /// The processor, as `plugin-host` and `fx-chain` name it: `fts:<name>`
    /// for Signal's own, `<format>:<id>` for a plug-in.
    #[must_use]
    pub fn processor(&self) -> PluginId {
        match self {
            Self::Signal(name) => PluginId::new(Format::BuiltIn, name.clone()),
            Self::Plugin(plugin) => PluginId::new(plugin.format.host_format(), plugin.id.clone()),
        }
    }

    /// Whether it's one of Signal's own instruments: played by notes, in a
    /// layer beside its effects.
    #[must_use]
    pub fn is_instrument(&self) -> bool {
        matches!(self, Self::Signal(name) if INSTRUMENTS.contains(&name.as_str()))
    }

    /// The block kind for `processor`; `name` is what a person calls a
    /// plug-in (a built-in's name is its id).
    #[must_use]
    pub fn from_processor(processor: &PluginId, name: impl Into<String>) -> Self {
        match PluginFormat::from_host_format(processor.format) {
            None => Self::Signal(processor.id.clone()),
            Some(format) => Self::Plugin(PluginRef {
                format,
                id: processor.id.clone(),
                name: name.into(),
                version: None,
            }),
        }
    }
}

impl fmt::Display for BlockKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Signal(name) => f.write_str(name),
            Self::Plugin(p) => write!(f, "{} ({:?})", p.name, p.format),
        }
    }
}

/// A third-party plugin, as a preset names it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct PluginRef {
    pub format: PluginFormat,
    /// The plugin's own id (a CLAP id, a VST3 class id).
    pub id: String,
    /// What a person calls it: "Valhalla Supermassive".
    pub name: String,
    /// The versions the preset was made with ("2.x").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// A plugin format. `clap`, `vst3` and `auv3` are Signal's own names; the
/// rest were added so that every format a track's chain can hold
/// (`plugin_host::Format`) is a block too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PluginFormat {
    Clap,
    Vst3,
    /// Audio Units: AUv3 on iOS and macOS (`plugin_host::Format::Au`).
    Auv3,
    /// VST 2.
    Vst,
    Lv2,
    /// REAPER's JSFX.
    Js,
}

impl PluginFormat {
    /// Where the format can load at all.
    #[must_use]
    pub const fn platforms(self) -> Platforms {
        match self {
            Self::Clap | Self::Vst3 | Self::Vst | Self::Js => Platforms::DESKTOP,
            Self::Auv3 => Platforms::only(Platform::Ios).with(Platform::Macos),
            Self::Lv2 => Platforms::only(Platform::Linux),
        }
    }

    /// The same format, as `plugin-host` names it.
    #[must_use]
    pub const fn host_format(self) -> Format {
        match self {
            Self::Clap => Format::Clap,
            Self::Vst3 => Format::Vst3,
            Self::Auv3 => Format::Au,
            Self::Vst => Format::Vst,
            Self::Lv2 => Format::Lv2,
            Self::Js => Format::Js,
        }
    }

    /// `format` as a plug-in format; `None` for the built-in one (Signal's
    /// own blocks).
    #[must_use]
    pub const fn from_host_format(format: Format) -> Option<Self> {
        match format {
            Format::Clap => Some(Self::Clap),
            Format::Vst3 => Some(Self::Vst3),
            Format::Vst => Some(Self::Vst),
            Format::Au => Some(Self::Auv3),
            Format::Lv2 => Some(Self::Lv2),
            Format::Js => Some(Self::Js),
            Format::BuiltIn => None,
        }
    }
}

fn is_one(wet: &f64) -> bool {
    *wet == 1.0
}

const fn one() -> f64 {
    1.0
}

/// How a plug-in's pins meet the channels of a chain wider than a pair
/// (REAPER's pin connector): for each pin it names, a mask of the chain's
/// channels it reads (an input) or writes (an output), bit `c` being channel
/// `c + 1` (several: their sum; none: nothing). A pin it doesn't name keeps
/// REAPER's default: pin `k` on channel `k + 1`. A plug-in's pins run port
/// after port: its main input's, then its sidechain's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Pins {
    /// (pin, channels) for the input pins it names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<(u32, u64)>,
    /// (pin, channels) for the output pins it names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<(u32, u64)>,
}

impl Pins {
    /// The channels input pin `pin` reads.
    #[must_use]
    pub fn input(&self, pin: u32) -> u64 {
        Self::of(&self.inputs, pin)
    }

    /// The channels output pin `pin` writes.
    #[must_use]
    pub fn output(&self, pin: u32) -> u64 {
        Self::of(&self.outputs, pin)
    }

    fn of(named: &[(u32, u64)], pin: u32) -> u64 {
        named
            .iter()
            .find(|(at, _)| *at == pin)
            .map_or_else(|| if pin < 64 { 1 << pin } else { 0 }, |(_, channels)| *channels)
    }
}

/// One block in a layer.
///
/// Saved as it is, but for a delay: one that leaves its sync and notes out
/// is read with the values it had when it was saved, and written stating
/// them ([`Block::state_delay_times`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(remote = "Self")]
#[schemars(rename = "Block")]
pub struct Block {
    /// Unique in its layer: what macros and actions address.
    pub id: String,
    pub kind: BlockKind,
    /// The name shown on it, when it isn't its kind's (a renamed effect).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Which of its family's algorithms the block runs (`ssl-e`, `plate`,
    /// `tape`): what its parameters are. `None`: the family's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub algorithm: Option<String>,
    /// The view it is shown through: a face package's id
    /// (`fts.comp.la2a-gray`), or `None` for its Pro. Saved with it; a face
    /// the library no longer has shows the Pro.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<String>,
    /// Values by parameter key ([`crate::parameter_key`]); a missing one is
    /// its default. A **named** parameter (Signal's own, a built-in
    /// processor's) holds its plain value, in its own units; a **numbered**
    /// one (a hosted plug-in's, by its index or id) holds its normalized
    /// position, 0 to 1.
    // Written as f32 before; the text reads the same.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, f64>,
    /// What it keeps in words, by key, as [`Self::params`] keeps numbers:
    /// what an EQ's bands are called (`name_3`), the instrument it is set
    /// for (`profile`). Nothing heard is in them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub texts: BTreeMap<String, String>,
    /// The layer this block listens to: a Gate's key (the piece's `Trig`),
    /// a Sample's hits (the layer whose trigger plays it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The file it needs (a NAM capture, a cab IR).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<AssetRef>,
    /// State that isn't parameters, base64: a plug-in's own. `None` for
    /// Signal's blocks, which keep all theirs in `params`.
    // One schema for the compiled-in block and its CLAP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// Switched off by the player.
    #[serde(default)]
    pub bypass: bool,
    /// Unloaded: takes no processing and passes its input through (a
    /// track effect's "offline").
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub unloaded: bool,
    /// How much of it is heard: 0 dry to 1 all of it (the default).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub wet: f64,
    /// Where the preset says this block needs to run, narrowing what its
    /// kind can do ("Valhalla Supermassive 2.x, desktop"). `None`: wherever
    /// its kind runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<Platforms>,
    /// Built instead where this block can't be: one of Signal's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<Box<Block>>,
    /// The mix phase it belongs to. `None`: a layer outside the mix
    /// method (a rig, an instrument), whose blocks run as they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<Phase>,
    /// The module it is part of, by the module's id in its layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    /// An offline block's result and what it was made from. `None` on a
    /// realtime block, and on an offline one never analysed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis: Option<Analysis>,
    /// Its pins on a chain wider than a pair ([`Pins`]), as its DAW had
    /// them. `None`: REAPER's default, every pin on its own channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pins: Option<Pins>,
    /// Original insert kept offline while this substitute plays, on the same chain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<String>,
    /// What swings its parameters while it plays, on top of what each is
    /// set or automated to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modulation: Vec<Route>,
}

impl Serialize for Block {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if !self.leaves_delay_times_out() {
            return Self::serialize(self, serializer);
        }
        let mut stated = self.clone();
        stated.state_delay_times(Since::Now);
        Self::serialize(&stated, serializer)
    }
}

impl<'de> Deserialize<'de> for Block {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut block = Self::deserialize(deserializer)?;
        block.state_delay_times(Since::Before);
        Ok(block)
    }
}

/// A block someone adds now, as JSON: what it leaves out is today's
/// default, not a saved block's.
pub(crate) fn new_block<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Block, D::Error> {
    let mut block = Block::deserialize(deserializer)?;
    block.state_delay_times(Since::Now);
    Ok(block)
}

impl Block {
    /// The slot number if the id is its canonical decimal spelling.
    #[must_use]
    pub fn slot_number(&self) -> Option<u64> {
        self.id.parse::<u64>().ok().filter(|n| n.to_string() == self.id)
    }

    /// A block of `kind`, with its defaults.
    #[must_use]
    pub fn new(id: impl Into<String>, kind: BlockKind) -> Self {
        Self {
            id: id.into(),
            kind,
            name: String::new(),
            algorithm: None,
            face: None,
            params: BTreeMap::new(),
            texts: BTreeMap::new(),
            key: None,
            asset: None,
            state: None,
            bypass: false,
            unloaded: false,
            wet: 1.0,
            requires: None,
            fallback: None,
            phase: None,
            module: None,
            analysis: None,
            pins: None,
            replaces: None,
            modulation: Vec::new(),
        }
    }

    /// Parameter `at` of `parameters`, its processor's list, as this block
    /// holds it, in the parameter's own units; `None` when it's never been
    /// set (its default). It is under its key; or, in a song from before
    /// effects kept names (the FTS suite's, from REAPER), under its place in
    /// the list, as a position from 0 to 1. With both, the key's is the one
    /// that plays, so it's the one held.
    ///
    /// A hosted plug-in's keys are its own numbers, never places.
    #[must_use]
    pub fn held(&self, parameters: &[Parameter], at: usize) -> Option<f64> {
        let parameter = parameters.get(at)?;
        match &parameter.id {
            ParameterId::Name(name) => self.params.get(name).copied().or_else(|| {
                let position = self.params.get(&at.to_string())?;
                Some(parameter.plain(Normalized::new(*position)))
            }),
            ParameterId::Number(_) => self.params.get(&parameter_key(&parameter.id)).copied(),
        }
    }

    /// One of Signal's own blocks, with its defaults.
    #[must_use]
    pub fn signal(id: impl Into<String>, block: impl Into<String>) -> Self {
        Self::new(id, BlockKind::Signal(block.into()))
    }

    /// In mix phase `phase`.
    #[must_use]
    pub const fn phase(mut self, phase: Phase) -> Self {
        self.phase = Some(phase);
        self
    }

    /// Listen to layer `layer` (a gate's key, a sample's hits).
    #[must_use]
    pub fn key(mut self, layer: impl Into<String>) -> Self {
        self.key = Some(layer.into());
        self
    }

    /// Run algorithm `id` of the block's family.
    #[must_use]
    pub fn algorithm(mut self, id: impl Into<String>) -> Self {
        self.algorithm = Some(id.into());
        self
    }

    #[must_use]
    pub fn param(mut self, id: impl Into<String>, value: f32) -> Self {
        self.params.insert(id.into(), f64::from(value));
        self
    }

    #[must_use]
    pub fn asset(mut self, asset: AssetRef) -> Self {
        self.asset = Some(asset);
        self
    }

    #[must_use]
    pub fn fallback(mut self, fallback: Self) -> Self {
        self.fallback = Some(Box::new(fallback));
        self
    }

    /// This block with no view said, nor what stands in for it: what it
    /// runs, which is the same through any view.
    #[must_use]
    pub fn without_view(mut self) -> Self {
        self.face = None;
        self.texts.clear();
        self.fallback = self.fallback.map(|block| Box::new(block.without_view()));
        self
    }

    /// The name to show: its own, else its plug-in's, else its kind's.
    #[must_use]
    pub fn shown_name(&self) -> &str {
        match (&self.kind, self.name.is_empty()) {
            (_, false) => &self.name,
            (BlockKind::Plugin(plugin), true) => &plugin.name,
            (BlockKind::Signal(name), true) => name,
        }
    }

    /// Whether it passes its input through untouched: bypassed, or
    /// unloaded.
    #[must_use]
    pub const fn is_off(&self) -> bool {
        self.bypass || self.unloaded
    }
}
