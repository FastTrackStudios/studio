//! Fixtures: what a fixture type is, as the engine addresses it, and which
//! fixtures a show has. Values and pure functions, so the patch, the show,
//! the stage and every test read a fixture the same way.
//!
//! - [`Attribute`], [`ColorChannel`], [`Curve`], [`ChannelMap`]: what a
//!   byte of a fixture means and how a value becomes that byte. Moved here
//!   from `lighting-vocabulary` (old `ignition-proto`), unchanged, with the
//!   same JSON; the libraries use them from here.
//! - [`FixtureType`]: a type **resolved**: its modes as channel maps with
//!   their rest values, its colour system, beam and pan/tilt ranges. The
//!   chart as a manual writes it (prose channel names, spans, ranges,
//!   unknown keys) stays the file format in `light-fixture`, which
//!   resolves it into this (`light_fixture::FixtureType::resolved`). GDTF
//!   comes in the same way (`gdtf`, through the stage's importer).
//! - [`Fixture`]: one fixture in a show: its number, type, mode and name.
//! - [`FixtureLibrary`] and [`FixtureAction`]: the types a show holds, what
//!   can be done to them, and when it's refused ([`FixtureLibrary::apply`]).
//!
//! **Names** are a type's identity, matched as the old library matched
//! them (`light-fixture/src/library.rs`, `normalize`): letters and digits
//! only, lower-cased, so `Uking Par 8ch` and `uking-par-8CH` are one type,
//! and a console name or alias can't be taken twice.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod curve;

use alloc::{
    collections::BTreeMap,
    string::{String, ToString},
    vec::Vec,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use curve::Curve;

/// Channels in a DMX universe: no mode is wider.
pub const UNIVERSE: u16 = 512;

/// GDTF-style attribute identity, not a raw DMX channel offset.
///
/// The patch resolves an attribute to bytes at output time; everything
/// upstream (presets, effects, the visualizer) programs against this
/// instead.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub enum Attribute {
    Dimmer,
    Pan,
    Tilt,
    /// The low byte of a 16-bit pan, on fixtures that have one. Never
    /// programmed directly: a cue writes `Pan` in degrees and the patch
    /// splits it across both bytes at output time (an 8-bit pan on a 540°
    /// yoke steps 2.1° at a time, a visible lurch).
    PanFine,
    /// The low byte of a 16-bit tilt: see `PanFine`.
    TiltFine,
    ColorAdd {
        channel: ColorChannel,
    },
    ColorWheel {
        slot: u16,
    },
    GoboWheel {
        slot: u16,
    },
    Zoom,
    Focus,
    Iris,
    Strobe,
    /// A fixture-specific attribute not modelled yet: GDTF profiles are
    /// large and this vocabulary doesn't aim to name all of them. Shared,
    /// not owned, so a copy of an attribute (a key the evaluator makes for
    /// every frame) never allocates; the JSON is the same string.
    Custom(alloc::sync::Arc<str>),
}

/// An emitter colour a fixture mixes with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub enum ColorChannel {
    Red,
    Green,
    Blue,
    White,
    Amber,
    Uv,
    Lime,
}

/// One fixture *personality*'s channel layout: which byte offset (0-based,
/// from the fixture's start address) resolves to which [`Attribute`]. The
/// shape QLC+'s channel list and GDTF's `DMXChannel` list both use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelMap {
    /// How many consecutive channels this mode occupies. It must match the
    /// real spacing to the next fixture patched, or two fixtures' values
    /// bleed into each other.
    pub footprint: u16,
    pub channels: Vec<(u16, Attribute)>,
    /// Per-attribute output curves; an attribute with no entry is
    /// [`Curve::Linear`]. Pan and tilt are encoded in degrees and take no
    /// curve. As JSON, a list of `[attribute, curve]` pairs (a JSON key has
    /// to be a string, and a `ColorAdd { channel }` isn't one).
    // r[impl files.venue.dmx-curves]
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", with = "curve::pairs")]
    #[schemars(with = "Vec<(Attribute, Curve)>")]
    pub curves: BTreeMap<Attribute, Curve>,
}

impl ChannelMap {
    /// A map with every curve linear.
    #[must_use]
    pub fn new(footprint: u16, channels: Vec<(u16, Attribute)>) -> Self {
        Self {
            footprint,
            channels,
            curves: BTreeMap::new(),
        }
    }

    /// The output curve for `attr`: linear unless the map says otherwise.
    #[must_use]
    pub fn curve_of(&self, attr: &Attribute) -> &Curve {
        static LINEAR: Curve = Curve::Linear;
        self.curves.get(attr).unwrap_or(&LINEAR)
    }

    /// The 0-based offset of `attr` within this fixture's footprint, if this
    /// personality has that attribute at all.
    #[must_use]
    pub fn offset_of(&self, attr: &Attribute) -> Option<u16> {
        self.channels.iter().find(|(_, a)| a == attr).map(|(o, _)| *o)
    }

    /// Why this map can't drive a fixture, if it can't: no channels at
    /// all, wider than a universe, or a channel outside its own footprint.
    pub fn check(&self) -> Result<(), FixtureError> {
        if self.footprint == 0 || self.footprint > UNIVERSE {
            return Err(FixtureError::BadFootprint { footprint: self.footprint });
        }
        match self.channels.iter().find(|(offset, _)| *offset >= self.footprint) {
            Some((offset, _)) => Err(FixtureError::ChannelPastFootprint {
                offset: *offset,
                footprint: self.footprint,
            }),
            None => Ok(()),
        }
    }
}

/// How sure the research behind a type is (the old `Confidence`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Confidence {
    /// From the manufacturer's manual.
    ManualFound,
    /// From a shop listing or a photograph of one.
    ListingOnly,
    /// Inferred.
    #[default]
    Guessed,
}

/// One mode of a type, resolved: the map the encoder addresses bytes
/// through, and where each channel rests when nothing drives it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Mode {
    pub channels: ChannelMap,
    /// `(0-based offset, value)` for every channel with a rest value: a
    /// shutter that rests closed is a fixture that never lights.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rest: Vec<(u16, u8)>,
    /// Where its strobe channel strobes. Empty: nobody said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strobes: Vec<StrobeRange>,
}

/// The bytes of a strobe channel it strobes in.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StrobeRange {
    pub from: u8,
    pub to: u8,
    /// Flashes a second at `from` and at `to`, where its manual says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hz: Option<(f32, f32)>,
    /// Fastest at `from`.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub falling: bool,
}

/// One slot of a colour or gobo wheel: its name and the DMX value that
/// selects it (the middle of its range).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WheelSlot {
    pub name: String,
    pub value: u8,
    /// The colour it is, by a colour's name, where the slot's own name
    /// isn't the one its colour is read by ("pink" charted as "pink /
    /// magenta" is magenta). Empty: the slot's name says it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub colour: String,
}

/// How a type makes colour: the emitters it mixes, and its wheel, if any.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ColourSystem {
    /// Mixing emitters, in the order the optics list them. Empty for a
    /// wheel-only or a white fixture.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emitters: Vec<ColorChannel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wheel: Vec<WheelSlot>,
    /// The wheel's slot order is a guess (the type's document says it
    /// wasn't checked against a fixture): a colour picked from it may land
    /// on a neighbouring slot in the room.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub wheel_guessed: bool,
}

/// The beam: angles in degrees, where known.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Beam {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beam_angle_deg: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field_angle_deg: Option<f32>,
}

/// How far a moving head turns: the whole travel, in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Movement {
    pub pan_deg: f32,
    pub tilt_deg: f32,
}

/// A fixture type, resolved: what the patch, the encoder, the colour solve
/// and the stage need, and nothing about how a manual wrote it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FixtureType {
    /// The name a console shows, and the type's identity.
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub manufacturer: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// Other names a venue's patch may call it by.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// By name: `"8ch"`, `"Extended"`.
    pub modes: BTreeMap<String, Mode>,
    #[serde(default)]
    pub colour: ColourSystem,
    #[serde(default)]
    pub beam: Beam,
    /// `None` for a fixture that doesn't move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub movement: Option<Movement>,
    #[serde(default)]
    pub confidence: Confidence,
}

impl FixtureType {
    /// A type with one mode.
    pub fn new(name: impl Into<String>, mode: impl Into<String>, channels: ChannelMap) -> FixtureType {
        FixtureType {
            name: name.into(),
            manufacturer: String::new(),
            model: String::new(),
            aliases: Vec::new(),
            modes: BTreeMap::from([(
                mode.into(),
                Mode {
                    channels,
                    rest: Vec::new(),
                    strobes: Vec::new(),
                },
            )]),
            colour: ColourSystem::default(),
            beam: Beam::default(),
            movement: None,
            confidence: Confidence::Guessed,
        }
    }

    /// Its name and every alias.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        core::iter::once(self.name.as_str()).chain(self.aliases.iter().map(String::as_str))
    }

    /// How many channels `mode` takes, if the type has it.
    #[must_use]
    pub fn footprint(&self, mode: &str) -> Option<u16> {
        self.modes.get(mode).map(|mode| mode.channels.footprint)
    }

    /// Why this type can't be held, if it can't: no name, no modes, or a
    /// mode whose map can't drive a fixture.
    pub fn check(&self) -> Result<(), FixtureError> {
        if normalize(&self.name).is_empty() {
            return Err(FixtureError::NoName);
        }
        if self.modes.is_empty() {
            return Err(FixtureError::NoModes { name: self.name.clone() });
        }
        self.modes.values().try_for_each(|mode| mode.channels.check())
    }
}

/// A name as a type is matched by: letters and digits, lower-cased
/// (`light-fixture/src/library.rs`, `normalize`).
#[must_use]
pub fn normalize(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A patched fixture's channel number, 1-based, as Eos and QLC+ count: what
/// a show, a group and a cue call a fixture by.
pub type ChanId = u32;

/// One fixture in a show: its number, its type and mode, and its name.
/// Where it's addressed and hung is the patch's (`patch`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Fixture {
    pub chan: ChanId,
    /// A type's name in the show's [`FixtureLibrary`].
    pub fixture_type: String,
    pub mode: String,
    /// What the desk labels it; empty is the type's name and number.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

/// The fixture types a show holds, by normalized name.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FixtureLibrary {
    types: BTreeMap<String, FixtureType>,
}

impl FixtureLibrary {
    /// The library holding `types`, each checked; the first of two with
    /// one name stays (the old loader's rule: a later file never displaces
    /// an earlier one). Returns the library and the types refused, with why.
    pub fn from_types(types: impl IntoIterator<Item = FixtureType>) -> (FixtureLibrary, Vec<(String, FixtureError)>) {
        let mut library = FixtureLibrary::default();
        let mut refused = Vec::new();
        for fixture_type in types {
            let name = fixture_type.name.clone();
            match library.apply(&FixtureAction::AddType { fixture_type }) {
                Ok(next) => library = next,
                Err(error) => refused.push((name, error)),
            }
        }
        (library, refused)
    }

    /// The type a name or alias names.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&FixtureType> {
        let key = normalize(name);
        self.types
            .get(&key)
            .or_else(|| self.types.values().find(|t| t.aliases.iter().any(|a| normalize(a) == key)))
    }

    /// Every type, by name.
    pub fn types(&self) -> impl Iterator<Item = &FixtureType> {
        self.types.values()
    }

    /// Whether `fixture`'s type and mode are in the library.
    pub fn check_fixture(&self, fixture: &Fixture) -> Result<&Mode, FixtureError> {
        let fixture_type = self.get(&fixture.fixture_type).ok_or_else(|| FixtureError::NoSuchType {
            name: fixture.fixture_type.clone(),
        })?;
        fixture_type.modes.get(&fixture.mode).ok_or_else(|| FixtureError::NoSuchMode {
            name: fixture_type.name.clone(),
            mode: fixture.mode.clone(),
        })
    }

    fn taken(&self, name: &str, except: Option<&str>) -> bool {
        let key = normalize(name);
        self.types
            .iter()
            .filter(|(own, _)| Some(own.as_str()) != except)
            .any(|(_, t)| t.names().any(|n| normalize(n) == key))
    }

    fn key_of(&self, name: &str) -> Result<String, FixtureError> {
        self.get(name)
            .map(|t| normalize(&t.name))
            .ok_or_else(|| FixtureError::NoSuchType { name: name.to_string() })
    }

    /// The library after `action`, or why it's refused. Removing a type a
    /// fixture still uses is the patch's to refuse (`patch`), which knows
    /// the fixtures.
    pub fn apply(&self, action: &FixtureAction) -> Result<FixtureLibrary, FixtureError> {
        let mut next = self.clone();
        match action {
            FixtureAction::AddType { fixture_type } => {
                fixture_type.check()?;
                if let Some(name) = fixture_type.names().find(|name| self.taken(name, None)) {
                    return Err(FixtureError::NameTaken { name: name.to_string() });
                }
                next.types.insert(normalize(&fixture_type.name), fixture_type.clone());
            }
            FixtureAction::ReplaceType { name, fixture_type } => {
                let key = self.key_of(name)?;
                fixture_type.check()?;
                if let Some(taken) = fixture_type.names().find(|n| self.taken(n, Some(&key))) {
                    return Err(FixtureError::NameTaken { name: taken.to_string() });
                }
                next.types.remove(&key);
                next.types.insert(normalize(&fixture_type.name), fixture_type.clone());
            }
            FixtureAction::RemoveType { name } => {
                let key = self.key_of(name)?;
                next.types.remove(&key);
            }
            FixtureAction::AddAlias { name, alias } => {
                let key = self.key_of(name)?;
                if normalize(alias).is_empty() {
                    return Err(FixtureError::NoName);
                }
                if self.taken(alias, None) {
                    return Err(FixtureError::NameTaken { name: alias.clone() });
                }
                if let Some(fixture_type) = next.types.get_mut(&key) {
                    fixture_type.aliases.push(alias.clone());
                }
            }
        }
        Ok(next)
    }
}

/// Everything anyone can do to the fixture types a show holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum FixtureAction {
    /// Add a type (from a fixture file, GDTF or a hand-written chart).
    AddType { fixture_type: FixtureType },
    /// Replace a type with a corrected one, keeping fixtures patched to it.
    ReplaceType { name: String, fixture_type: FixtureType },
    /// Remove a type.
    RemoveType { name: String },
    /// Let a venue's model string name a type.
    AddAlias { name: String, alias: String },
}

/// Why a fixture action was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum FixtureError {
    #[error("a fixture type needs a name with a letter or digit in it")]
    NoName,
    #[error("{name} has no modes")]
    NoModes { name: String },
    #[error("a mode {footprint} channels wide doesn't fit a universe of 1 to {UNIVERSE}")]
    BadFootprint { footprint: u16 },
    #[error("channel offset {offset} is outside the mode's {footprint} channels")]
    ChannelPastFootprint { offset: u16, footprint: u16 },
    #[error("there's already a fixture type called {name}")]
    NameTaken { name: String },
    #[error("there's no fixture type {name}")]
    NoSuchType { name: String },
    #[error("{name} has no mode {mode}")]
    NoSuchMode { name: String, mode: String },
}

/// The JSON Schema of [`FixtureAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(FixtureAction)
}

#[cfg(test)]
mod tests;
