//! A material's knowledge, as data: the classes of event it has, the words
//! that name each class's tracks, where each class is written as MIDI, how
//! each is leveled, where its fundamental lies, and the settings it is
//! edited with. Nothing in the editing tools knows a drum: the drums are
//! one [`Preset`], shipped as a value by `edit-classes-dsp`
//! (`edit_classes_dsp::presets::drums()`), with old Studio's numbers.

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{ClassLabel, DetectPatch, Patch};

/// One class of event in a preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClassSpec {
    pub label: ClassLabel,
    /// Words (whole tokens, any case) in a track or folder name that make
    /// it this class's source: `k`, `kick` for the drums preset's `Kick`.
    #[serde(default)]
    pub tokens: Vec<String>,
    /// Words found anywhere in a name, after no token matched.
    #[serde(default)]
    pub contains: Vec<String>,
    /// Whether events of it are detected and edited (false: drawn for
    /// context only, like a kit's cymbals and rooms).
    #[serde(default = "yes")]
    pub detects: bool,
    /// Whether its tracks are drawn one row each rather than summed.
    #[serde(default)]
    pub splits_members: bool,
    /// The MIDI note it is written on, when it is.
    #[serde(default)]
    pub note: Option<u8>,
    /// How far a leveling brings its events toward their median, percent
    /// (100: all to one level).
    #[serde(default)]
    pub consistency: Option<f64>,
    /// Where its fundamental lies, Hz (low, high).
    #[serde(default)]
    pub band_hz: Option<(f64, f64)>,
    /// Which bank of a groove's slots it counts in, so two classes on one
    /// beat count as two slots (the old fill finder's `Piece::shift`).
    #[serde(default)]
    pub slot_bank: u8,
    /// Draw order, top to bottom: lower first.
    #[serde(default)]
    pub order: i32,
    /// The lane it is drawn and edited in, when it shares one with other
    /// classes (each tom its own class, all in one `Toms` lane); none: its own.
    #[serde(default)]
    pub lane: Option<ClassLabel>,
}

fn yes() -> bool {
    true
}

impl ClassSpec {
    /// A class that is detected, with no names, note or numbers.
    pub fn new(label: impl Into<String>) -> ClassSpec {
        ClassSpec {
            label: ClassLabel::new(label),
            tokens: Vec::new(),
            contains: Vec::new(),
            detects: true,
            splits_members: false,
            note: None,
            consistency: None,
            band_hz: None,
            slot_bank: 0,
            order: 0,
            lane: None,
        }
    }
}

/// A material: its classes and how it is edited.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Preset {
    pub name: String,
    #[serde(default)]
    pub classes: Vec<ClassSpec>,
    /// The class nothing else claims (`Other`); none: such a track is no
    /// class's.
    #[serde(default)]
    pub fallback: Option<ClassLabel>,
    /// Folder names that are the whole group itself and so claim no class
    /// (`Drums`, `Kit`).
    #[serde(default)]
    pub group_folders: Vec<String>,
    /// Words that mark a track as a key track (a trigger, a DI): a whole token.
    #[serde(default)]
    pub key_tokens: Vec<String>,
    /// Words that park a track (drawn faded, not detected): anywhere in its name.
    #[serde(default)]
    pub parked: Vec<String>,
    /// The edit settings this material starts with.
    #[serde(default)]
    pub settings: Patch,
    /// The detector settings it starts with.
    #[serde(default)]
    pub detect: DetectPatch,
}

impl Preset {
    /// A preset of one plain class, `Event`: what a material with no
    /// preset is edited as.
    #[must_use]
    pub fn plain() -> Preset {
        Preset {
            name: String::from("plain"),
            classes: alloc::vec![ClassSpec::new("Event")],
            ..Preset::default()
        }
    }

    #[must_use]
    pub fn class(&self, label: &ClassLabel) -> Option<&ClassSpec> {
        self.classes.iter().find(|c| &c.label == label)
    }

    /// The lane `label` is drawn in: its own, or the one it shares.
    #[must_use]
    pub fn lane_of<'a>(&'a self, label: &'a ClassLabel) -> &'a ClassLabel {
        self.class(label).and_then(|c| c.lane.as_ref()).unwrap_or(label)
    }
}
