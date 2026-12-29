//! A chain: layers of blocks, grouped into modules and mix phases, with
//! macros over the whole.
//!
//! ```text
//! Chain ── lanes: [Layer] ── blocks: [Block]        (in order)
//!   │                  ├── modules: [Module]       (named groups of its blocks)
//!   │                  ├── trims / bypass_phases   (the mix phases)
//!   │                  └── to / sends / trigger    (where it goes, what it detects)
//!   └── macros: [Macro] ── targets: [MacroTarget]  (layer, block, parameter)
//! ```
//!
//! - **Block** ([`crate::Block`]): one processor.
//! - **Module** ([`Module`]): blocks of one layer that belong together (an
//!   amp and its cab, a channel strip), named, bypassed and saved as one.
//!   A block says which module it is in; a module's blocks need not be
//!   next to each other.
//! - **Layer** ([`Layer`], stored as a *lane*): an ordered chain from some
//!   inputs to the outputs or into another layer, with sends beside it.
//!   Several layers are parallel paths (a kit's pieces, a dry and a wet
//!   path); a track's plain effects are one layer.
//! - **Chain** ([`Chain`]): every layer and the macros: a rig, a kit, or
//!   a track's effects.
//!
//! Moved from `signal-dsp` (`state.rs`: `Preset`, `LaneSpec`, `SendSpec`,
//! `BlockPort`, `TriggerSpec`, `MidiHitSpec`, `Phase`, `PhaseTrim`,
//! `MacroSpec`, `MacroTarget`, `MacroMode`), renamed for what they are;
//! serialized names are unchanged, and what was added (`Module`,
//! `Chain::bypass`, `Macro::value`) is left out when it holds its default.

use alloc::string::String;
use alloc::vec::Vec;

use parameters::Normalized;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::block::Block;
use crate::notes::Notes;

const fn two() -> u16 {
    2
}

/// A rig, a chain or a kit: what an instance plays and what a track's
/// effects are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Chain {
    pub name: String,
    /// Input channels the multi-channel mode takes.
    #[serde(default = "two")]
    pub inputs: u16,
    /// Output channels the multi-channel mode gives.
    #[serde(default = "two")]
    pub outputs: u16,
    /// The layers.
    pub lanes: Vec<Layer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macros: Vec<Macro>,
    /// The whole chain switched off: its input passes through.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub bypass: bool,
}

/// A chain from some input channels to some output channels, or into
/// another layer (a bus). Stored as a *lane*.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Layer {
    pub name: String,
    /// The port this layer belongs to in the per-track mode (`Kick/In`):
    /// the instance on that track runs it. `None`: every port's instance
    /// that has no layer of its own runs it (a plain chain or rig).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<String>,
    /// Input channels, 0-based (multi-channel mode). One is mono, fed to
    /// both sides of the chain; two are a stereo pair; none, an instrument
    /// layer that only plays from MIDI. In the per-track mode a layer takes
    /// the track's first one or two channels instead.
    #[serde(default)]
    pub input: Vec<u16>,
    /// First output channel (the pair `output`, `output + 1`), when the
    /// layer goes to the outputs rather than to another layer (`to`).
    #[serde(default)]
    pub output: u16,
    /// The layer this one feeds instead of the outputs: a bus (`Kick`,
    /// `Drums`). A layer fed by others sums them into its own input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// Copies of this layer into other layers, beside where it goes: the
    /// parallel compressors, the reverb returns, a Sub fed by the Sum.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<LayerSend>,
    /// Detect drum hits on this layer's input (a `Trig` mic): blocks keyed
    /// to this layer are played by them (a Sample) and keyed by its audio
    /// (a Gate).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<Trigger>,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub mute: bool,
    pub blocks: Vec<Block>,
    /// The layer's modules: named groups of its blocks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modules: Vec<Module>,
    /// Each phase's gain-neutral make-up (measured: `Graph::phase_levels`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trims: Vec<PhaseTrim>,
    /// Phases switched off, all their blocks at once (and their make-up).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bypass_phases: Vec<Phase>,
    /// Notes that are a piece's hits: a note-on of `note` on this layer's
    /// MIDI is a hit of the layer `piece` (its trigger's), at its velocity,
    /// published to the session. A Sample track's own note, a drum-hits
    /// track's every piece.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub midi_hits: Vec<MidiHit>,
    /// Which notes its blocks are played, and how: a split, a strength
    /// layer, an octave up. Hits ([`trigger`](Self::trigger),
    /// [`midi_hits`](Self::midi_hits)) are found in all of them.
    #[serde(default, skip_serializing_if = "Notes::is_all")]
    pub notes: Notes,
    /// How a chain view shows this layer's blocks: the id of the form
    /// factor its faces are drawn in (`pedal` for a pedalboard, `rack_2u`
    /// for a rack, `lane` for a strip: the `face` kit's ids). `None`: the
    /// view's own choice. How it looks, never how it sounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<String>,
}

/// Blocks of one layer that belong together: an amp and its cab, a
/// channel strip, a "drive" section. A block names its module
/// ([`Block::module`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Module {
    /// Unique in its layer.
    pub id: String,
    pub name: String,
    /// Every block of it switched off at once.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub bypass: bool,
}

/// A note that is a piece's hit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MidiHit {
    pub note: u8,
    /// The piece's layer (its trigger: what gates and samples key on).
    pub piece: String,
}

/// A send from a layer to another.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LayerSend {
    /// The layer it feeds.
    pub to: String,
    #[serde(default)]
    pub gain_db: f32,
    /// Taken before the layer's chain (the raw mics into a Sub), rather
    /// than after it (the default: what the layer sounds like).
    #[serde(default)]
    pub pre: bool,
    /// A send by port: one named output of one of the layer's blocks (a
    /// multi-mic sampler's `room`, its `oh`) rather than the layer's own
    /// audio. Taken where that block puts it out, before the layer's fader;
    /// `pre` is then beside the point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<BlockPort>,
}

/// One named output of a block: what a send by port takes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlockPort {
    /// The block's id in its layer.
    pub block: String,
    /// The output's name (an engine port: `room`).
    pub port: String,
}

impl LayerSend {
    #[must_use]
    pub fn to(layer: impl Into<String>, gain_db: f32) -> Self {
        Self {
            to: layer.into(),
            gain_db,
            pre: false,
            port: None,
        }
    }

    /// This send by port: output `port` of block `block` of its layer.
    #[must_use]
    pub fn port(mut self, block: impl Into<String>, port: impl Into<String>) -> Self {
        self.port = Some(BlockPort {
            block: block.into(),
            port: port.into(),
        });
        self
    }

    #[must_use]
    pub fn pre(mut self) -> Self {
        self.pre = true;
        self
    }
}

/// Hit detection on a layer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Trigger {
    /// Above this (dBFS) a transient is a hit.
    #[serde(default = "default_trigger_db")]
    pub threshold_db: f32,
    /// A MIDI note that is also a hit of this layer: the host's hit
    /// markers placed as MIDI (Studio's `HITS_MIDI`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<u8>,
}

const fn default_trigger_db() -> f32 {
    -30.0
}

/// The mix phase a block belongs to: the pass of the mix it is part of,
/// in the order a chain runs them (Studio's `session::mix_phases`, by the
/// same slugs). Balance (gain staging and the faders) has no blocks, so
/// it isn't one here.
///
/// A layer's blocks run phase by phase, each phase's blocks together, and
/// each phase is gain neutral: its [`PhaseTrim`] brings it back to the
/// level it was given, so the chain sounds as loud on as bypassed and the
/// faders do the balance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// Make the signal usable: the live Rescue EQ, a trigger-keyed gate
    /// (the offline work, phase, alignment, consistency compression, is
    /// rendered before Signal sees it).
    Rescue,
    /// The sound of the track: stylized compression (groove, punch,
    /// thickness), tonal EQ, saturation, parallel filters, parallel
    /// compression.
    Tone,
    /// Take off what Tone exposed: de-essing, resonance suppression,
    /// clipping.
    Polish,
    /// How tracks sit against each other: relational EQ, separation,
    /// sidechain dynamics.
    Relational,
    /// Front to back: panning, reverb, delay, ambience.
    Depth,
    /// The choices: throws, creative filters, sound design.
    Creative,
}

impl Phase {
    /// Every phase with blocks, in the order a chain runs them.
    pub const ALL: [Self; 6] = [
        Self::Rescue,
        Self::Tone,
        Self::Polish,
        Self::Relational,
        Self::Depth,
        Self::Creative,
    ];

    /// Studio's slug for it.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Rescue => "rescue",
            Self::Tone => "tone",
            Self::Polish => "polish",
            Self::Relational => "relational",
            Self::Depth => "depth",
            Self::Creative => "creative",
        }
    }
}

/// A phase's make-up: what brings it back to the level it was given.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PhaseTrim {
    pub phase: Phase,
    pub gain_db: f32,
}

/// A macro knob: one of the chain's macro parameters, driving block
/// parameters by id (never a block's internals), so it works the same on
/// a compiled-in block and on its CLAP.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Macro {
    pub name: String,
    pub targets: Vec<MacroTarget>,
    /// Where the knob is, 0 to 1. A target in [`MacroMode::Set`] follows it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub value: Normalized,
}

fn is_zero(value: &Normalized) -> bool {
    value.get() == 0.0
}

/// One parameter a macro moves.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MacroTarget {
    /// The layer, by name.
    pub lane: String,
    /// The block, by id.
    pub block: String,
    /// The parameter, by id.
    pub param: String,
    #[serde(default)]
    pub mode: MacroMode,
    /// `Set`: the plain value at macro 0 and at macro 1 (either way
    /// round). `Modulate`: the normalized offset at macro 0 and at 1.
    pub min: f32,
    pub max: f32,
}

impl MacroTarget {
    /// The value a `Set` target takes with the knob at `value`: along its
    /// range, linearly.
    #[must_use]
    pub fn at(&self, value: Normalized) -> f32 {
        #[allow(clippy::cast_possible_truncation)]
        let k = value.get() as f32;
        self.min + (self.max - self.min) * k
    }
}

/// How a macro drives its parameter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum MacroMode {
    /// It sets the parameter's value.
    #[default]
    Set,
    /// It offsets the parameter's own value, which is kept
    /// (`CLAP_EVENT_PARAM_MOD` on a CLAP backend).
    Modulate,
}

impl Chain {
    /// A chain of one stereo layer, `Main`, holding `blocks`: a track's
    /// plain effects.
    #[must_use]
    pub fn serial(name: impl Into<String>, blocks: Vec<Block>) -> Self {
        let mut chain = Self::passthrough();
        chain.name = name.into();
        chain.lanes[0].blocks = blocks;
        chain
    }

    /// This chain with no block's view said ([`Block::without_view`]): what
    /// it runs. Two that differ in their views alone run the same.
    #[must_use]
    pub fn without_views(mut self) -> Self {
        for layer in &mut self.lanes {
            layer.blocks = core::mem::take(&mut layer.blocks).into_iter().map(Block::without_view).collect();
        }
        self
    }

    /// Stereo in, stereo out, nothing in between.
    #[must_use]
    pub fn passthrough() -> Self {
        Self {
            name: "Passthrough".into(),
            inputs: 2,
            outputs: 2,
            lanes: alloc::vec![Layer {
                name: MAIN.into(),
                port: None,
                input: alloc::vec![0, 1],
                output: 0,
                gain_db: 0.0,
                mute: false,
                blocks: Vec::new(),
                ..Layer::default()
            }],
            macros: Vec::new(),
            bypass: false,
        }
    }

    /// The layer called `name`.
    #[must_use]
    pub fn layer(&self, name: &str) -> Option<&Layer> {
        self.lanes.iter().find(|l| l.name == name)
    }

    /// The piece a block keyed by `key` follows, as the host's placed hits
    /// (`PlannedHits`) and the session's name it: the layer of the chain
    /// called `key` (its index), or, for a key no layer of the chain runs
    /// (a trigger on a track of its own: a gate on the kick's folder keyed
    /// by `Drums/Kick/Sum/Trig`), a number after the layers, the keys
    /// counted in the order they first appear. `None`: no layer and no
    /// block's key.
    #[must_use]
    pub fn key_piece(&self, key: &str) -> Option<u16> {
        let at = match self.lanes.iter().position(|l| l.name == key) {
            Some(lane) => lane,
            None => self.lanes.len().checked_add(self.outside_keys().iter().position(|k| *k == key)?)?,
        };
        u16::try_from(at).ok()
    }

    /// The keys of the chain's blocks that name no layer of it, each once,
    /// in the order they first appear: tracks whose hits the host places.
    #[must_use]
    pub fn outside_keys(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for key in self.lanes.iter().flat_map(|l| &l.blocks).filter_map(|b| b.key.as_deref()) {
            if !out.contains(&key) && !self.lanes.iter().any(|l| l.name == key) {
                out.push(key);
            }
        }
        out
    }

    /// Whether block `block` of layer `layer` passes its input through:
    /// itself, its module, its phase or the whole chain switched off.
    #[must_use]
    pub fn is_block_off(&self, layer: &Layer, block: &Block) -> bool {
        self.bypass
            || block.is_off()
            || block.phase.is_some_and(|phase| layer.bypass_phases.contains(&phase))
            || block
                .module
                .as_deref()
                .is_some_and(|module| layer.modules.iter().any(|m| m.id == module && m.bypass))
    }
}

/// The layer a chain of one layer calls its own.
pub const MAIN: &str = "Main";

impl Layer {
    /// The block with id `id`.
    #[must_use]
    pub fn block(&self, id: &str) -> Option<&Block> {
        self.blocks.iter().find(|b| b.id == id)
    }

    /// The module with id `id`.
    #[must_use]
    pub fn module(&self, id: &str) -> Option<&Module> {
        self.modules.iter().find(|m| m.id == id)
    }

    /// The blocks of module `id`, in order.
    pub fn module_blocks<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Block> + 'a {
        self.blocks.iter().filter(move |b| b.module.as_deref() == Some(id))
    }
}
