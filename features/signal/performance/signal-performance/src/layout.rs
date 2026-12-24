//! How a profile's rig is laid out on the routing grid: its modules in
//! signal order, each with its name, its colour and its slots, each slot
//! the blocks (by id) that can fill it. A value the profile carries
//! ([`Profile::layout`](crate::Profile::layout)); a profile with none is
//! drawn on [`guitar`]'s.
//!
//! [`guitar`] is old Signal's guitar rig: the chain old Studio built for
//! every guitar patch (`rigs/guitar/src/profiles.rs`, each block tagged
//! with its module) with the colours its grid drew each module in. The
//! old-Signal importer gives it to every profile it imports, and the
//! worship guitar starter carries it.

use alloc::{string::String, vec::Vec};

use serde::{Deserialize, Serialize};

/// One module of the grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Module {
    pub name: String,
    /// `#rrggbb`.
    pub colour: String,
    /// No box and no header: what the guitar meets before any module (the
    /// input column).
    #[serde(default)]
    pub bare: bool,
    pub slots: Vec<Slot>,
}

/// One slot of a module.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub name: String,
    /// The kind of block it holds (`drive`, `amp`, `delay`…): what it is
    /// drawn as when nothing fills it.
    pub kind: String,
    /// The blocks that fill it, by id, the first the patch has.
    pub blocks: Vec<String>,
    /// Drawn empty (dashed), not off, when the patch has none of its
    /// blocks: a pedal slot, a second amp.
    #[serde(default)]
    pub open: bool,
}

/// `(name, kind, ids, open)`.
type SlotDef = (&'static str, &'static str, &'static [&'static str], bool);

const MODULES: [(&str, &str, bool, &[SlotDef]); 9] = [
    (
        "Input",
        "#6b7280",
        true,
        &[
            ("Pre Comp", "compressor", &["precomp"], false),
            ("Pitch", "pitch", &["pitch", "harmonizer", "synth"], false),
            ("Filter", "filter", &["filter"], false),
            ("Volume Pedal", "volume", &["volume"], false),
        ],
    ),
    (
        "Drive",
        "#f97316",
        false,
        &[
            ("Clean Boost", "boost", &["boost-pedal"], true),
            ("Drive 1", "drive", &["drive-1", "drive", "kilt"], true),
            ("Drive 2", "drive", &["drive-2"], true),
            ("Drive 3", "drive", &["drive-3"], true),
        ],
    ),
    (
        "Pre-FX",
        "#6b7280",
        false,
        &[
            ("Chorus", "chorus", &["premod"], false),
            ("Delay", "delay", &["predelay"], false),
            ("Tremolo", "trem", &["premotion"], false),
            ("Verb", "reverb", &["spring"], false),
        ],
    ),
    (
        "Amp",
        "#eab308",
        false,
        &[
            ("Amp L", "amp", &["amp", "hammer"], true),
            ("Amp R", "amp", &["amp-r", "amp2"], true),
            ("Amp EQ", "eq", &["ampeq"], false),
        ],
    ),
    (
        "Dynamics",
        "#6b7280",
        false,
        &[
            ("Gate", "gate", &["gate"], false),
            ("Post Comp", "compressor", &["comp"], false),
            ("Boost", "volume", &["boost"], false),
            ("Patch Trim", "volume", &["trim"], false),
        ],
    ),
    (
        "Motion",
        "#34d399",
        false,
        &[
            ("Tremolo", "trem", &["trem"], false),
            ("Vibrato", "vibrato", &["vibrato"], false),
            ("Rotary", "rotary", &["rotary"], false),
        ],
    ),
    (
        "Modulation",
        "#22d3ee",
        false,
        &[
            ("Chorus", "chorus", &["chorus"], false),
            ("Flanger", "flanger", &["flanger"], false),
            ("Phaser", "phaser", &["phaser"], false),
        ],
    ),
    (
        "Time",
        "#6366f1",
        false,
        &[
            ("DLY 1", "delay", &["delay"], false),
            ("DLY 2", "delay", &["delay2"], false),
            ("VERB 1", "reverb", &["verb"], false),
            ("VERB 2", "reverb", &["verb2"], false),
        ],
    ),
    (
        "Master",
        "#6b7280",
        false,
        &[
            ("Master EQ", "eq", &["mastereq"], false),
            ("Limiter", "compressor", &["limit"], false),
        ],
    ),
];

/// Old Signal's guitar rig: Pre Comp → Pitch → Filter → Volume Pedal →
/// Drive → Pre-FX → Amp → Dynamics → Motion → Modulation → Time → Master,
/// its slots on the ids the importer and the starters give their blocks.
#[must_use]
pub fn guitar() -> Vec<Module> {
    MODULES
        .iter()
        .map(|&(name, colour, bare, slots)| Module {
            name: name.into(),
            colour: colour.into(),
            bare,
            slots: slots
                .iter()
                .map(|&(name, kind, ids, open)| Slot {
                    name: name.into(),
                    kind: kind.into(),
                    blocks: ids.iter().map(|&id| id.into()).collect(),
                    open,
                })
                .collect(),
        })
        .collect()
}
