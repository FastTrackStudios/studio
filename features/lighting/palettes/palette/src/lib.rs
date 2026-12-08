//! **Palettes** (#868, cut to what the desk of #1149 needs): the named,
//! typed things a lighting desk's buttons, a cue, a lighting item's clip
//! and a generated show all pick from, each one *what*, never *who* (a
//! palette is put on a target where it's used).
//!
//! - Five kinds ([`PaletteKind`]): a **colour** (one colour, or a
//!   [`Split`] of several across a selection), a **position** (a focus
//!   point, a direction, or pan and tilt), a **beam** (attribute values set
//!   together: zoom, iris, a gobo), an **intensity** (a level), an **FX**
//!   (an effect by name with its timing).
//! - **Schemes** ([`Scheme`]): named slots (`Primary`, `Accent`…) each
//!   naming a colour palette. The scheme in use ([`Palettes::scheme`])
//!   puts its slots among the colours, so a colour entry that names a slot
//!   re-colours with the scheme and with nothing else: a song is coloured
//!   by choosing its scheme ([`PaletteAction::SetScheme`]).
//! - [`PaletteRef`]: a palette by kind and name, what everything that uses
//!   one stores; [`Target`]: who it's put on.
//!
//! The rule ([`Palettes::apply`]): names are unique within a kind; a body
//! is checked (colours and levels 0 to 1, finite); a palette something
//! names (a split, a scheme's slot) can't be removed (the refusal lists
//! who names it), and renaming one renames the references. Building
//! actions ([`Palettes::actions_to`]) take any set of palettes to any
//! other, for the session text and undo.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

#[cfg(test)]
mod tests;

use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Who a palette is put on (a lighting item's lane or clip, a desk's
/// column): the forms of `patch::Selection` a show names directly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// A patch group by name.
    Group(String),
    /// A profile role ("Wash", "Movers"), bound per venue.
    Role(String),
    /// These fixtures, in this order.
    Fixtures(Vec<fixture::ChanId>),
    /// Every fixture carrying this tag.
    Tag(String),
    /// Everyone any of these names, in order, each once.
    Union(Vec<Target>),
    /// Those of `of` on one side of a plane through the stage: `axis`
    /// compared with `at` metres (`x < 0` is stage left of centre).
    Half {
        of: alloc::boxed::Box<Target>,
        axis: patch::Axis,
        cmp: patch::Cmp,
        at: f64,
    },
}

impl Target {
    /// The same target as a selection.
    #[must_use]
    pub fn selection(&self) -> patch::Selection {
        match self {
            Target::Group(name) => patch::Selection::Group(name.clone()),
            Target::Role(name) => patch::Selection::Role(name.clone()),
            Target::Fixtures(chans) => patch::Selection::Chans(chans.clone()),
            Target::Tag(name) => patch::Selection::Tag(name.clone()),
            Target::Union(all) => patch::Selection::Union(all.iter().map(Target::selection).collect()),
            Target::Half { of, axis, cmp, at } => patch::Selection::Where {
                of: alloc::boxed::Box::new(of.selection()),
                filter: patch::Where::Half {
                    axis: *axis,
                    cmp: *cmp,
                    at: *at,
                },
            },
        }
    }
}

/// The kinds of palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PaletteKind {
    Colour,
    Position,
    Beam,
    Intensity,
    Fx,
}

/// What every palette carries so a library stays navigable.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Meta {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// A path such as `Warm/Sunsets`; empty: the top.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
}

/// A colour: red, green and blue, 0 to 1 (what the fixture's own emitters
/// are solved to make), and optionally what it means beyond them, how its
/// mix is chosen and per-fixture values: the same fields, written the same
/// way, as `light_colour::ColorPreset` (its name aside), so one converts to
/// the other exactly.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Colour {
    pub red: f32,
    pub green: f32,
    pub blue: f32,
    /// What the colour means beyond its triple (a colour temperature, a
    /// chromaticity, a gel); none: the triple is the meaning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent: Option<Intent>,
    /// 0 to 1: 1 favours the fewest, narrowest emitters, 0 the broadest
    /// mix; none lets the fixture choose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<f32>,
    /// Values for some fixture types or fixtures; the triple for the rest.
    #[serde(default, skip_serializing_if = "Scope::is_universal")]
    pub scope: Scope,
}

impl Colour {
    /// Just a triple.
    #[must_use]
    pub fn rgb(red: f32, green: f32, blue: f32) -> Colour {
        Colour {
            red,
            green,
            blue,
            ..Colour::default()
        }
    }
}

/// A red, green and blue triple, 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Rgb {
    pub red: f32,
    pub green: f32,
    pub blue: f32,
}

/// What a colour means beyond its triple.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Intent {
    Rgb(Rgb),
    /// A chromaticity and its luminance.
    Xy {
        x: f32,
        y: f32,
        #[serde(rename = "Y", default = "one")]
        luminance: f32,
    },
    /// A colour temperature, kelvin, and its green/magenta tint.
    Cct {
        kelvin: f32,
        #[serde(default)]
        tint: f32,
    },
    /// A manufacturer's swatch (`Lee`, `201`).
    Gel {
        manufacturer: String,
        number: String,
    },
}

const fn one() -> f32 {
    1.0
}

/// Which fixtures a colour's values are for.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// The triple, for every fixture.
    #[default]
    Universal,
    /// A triple per fixture type (`manufacturer model`), the colour's own
    /// for other types.
    Global(BTreeMap<String, Rgb>),
    /// A triple per fixture, by its number.
    Selective(BTreeMap<u32, Rgb>),
}

impl Scope {
    #[must_use]
    pub fn is_universal(&self) -> bool {
        *self == Scope::Universal
    }
}

/// How a split's colours meet a selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Distribute {
    /// Repeated across it in order: A B A B.
    #[default]
    Cycle,
    /// A gradient from the first colour to the last.
    Spread,
    /// As many runs as colours: A A B B.
    Block,
}

/// Several colours across a selection: each a colour palette or a slot of
/// the scheme in use, by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Split {
    pub colours: Vec<String>,
    #[serde(default)]
    pub distribute: Distribute,
}

/// Where a position palette points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "aim", rename_all = "snake_case")]
pub enum Position {
    /// A point in the room, metres (x across, y downstage, z up): every
    /// beam converges on it.
    FocusPoint { x: f64, y: f64, z: f64 },
    /// A direction in the room: every beam parallel to it.
    Direction { x: f64, y: f64, z: f64 },
    /// Pan and tilt, degrees from the middle of each fixture's range.
    PanTilt { pan: f32, tilt: f32 },
}

/// A beam palette: attribute values set together (zoom, iris, focus, a
/// gobo slot, a prism), each 0 to 1 of its range.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Beam {
    pub values: Vec<(fixture::Attribute, f32)>,
}

/// An intensity palette: a level, 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Intensity {
    pub level: f32,
}

/// An FX palette: an effect (the catalogue's, or the show library's) by
/// name, with its page parameters, its loop length in bars and a trick
/// preset by name.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Fx {
    pub effect: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bars: Option<f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trick_preset: Option<String>,
}

/// What a palette holds: its kind's body, tagged by `kind`
/// (`{"kind": "colour", "red": 1, "green": 0, "blue": 0}`; a split is
/// `"kind": "split"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Body {
    Colour(Colour),
    Split(Split),
    Position(Position),
    Beam(Beam),
    Intensity(Intensity),
    Fx(Fx),
}

impl Body {
    /// Its kind (a split is a colour palette).
    #[must_use]
    pub fn kind(&self) -> PaletteKind {
        match self {
            Body::Colour(_) | Body::Split(_) => PaletteKind::Colour,
            Body::Position(_) => PaletteKind::Position,
            Body::Beam(_) => PaletteKind::Beam,
            Body::Intensity(_) => PaletteKind::Intensity,
            Body::Fx(_) => PaletteKind::Fx,
        }
    }
}

/// A palette: its name (unique within its kind), what it holds, its meta.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Palette {
    pub name: String,
    pub body: Body,
    #[serde(default)]
    pub meta: Meta,
}

impl Palette {
    #[must_use]
    pub fn new(name: impl Into<String>, body: Body) -> Palette {
        Palette {
            name: name.into(),
            body,
            meta: Meta::default(),
        }
    }

    #[must_use]
    pub fn kind(&self) -> PaletteKind {
        self.body.kind()
    }

    /// What a surface shows of it.
    #[must_use]
    pub fn swatch(&self, palettes: &Palettes) -> Swatch {
        match &self.body {
            Body::Colour(colour) => Swatch::Colours(alloc::vec![colour.clone()]),
            Body::Split(split) => Swatch::Colours(split.colours.iter().filter_map(|name| palettes.colour(name)).collect()),
            Body::Position(_) => Swatch::Position,
            Body::Beam(_) => Swatch::Beam,
            Body::Intensity(intensity) => Swatch::Level(intensity.level),
            Body::Fx(fx) => Swatch::Fx(fx.effect.clone()),
        }
    }
}

/// What a control shows of a palette (#868: a colour chip, a position or
/// beam glyph, a level, an effect's name).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "swatch", content = "of", rename_all = "snake_case")]
pub enum Swatch {
    /// One colour, or a split's colours in order (a name that resolves to
    /// nothing is left out).
    Colours(Vec<Colour>),
    Position,
    Beam,
    Level(f32),
    Fx(String),
}

/// A palette by kind and name: what everything that uses one stores.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct PaletteRef {
    pub kind: PaletteKind,
    pub name: String,
}

/// A scheme: named slots, each naming a colour palette.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Scheme {
    pub name: String,
    #[serde(default)]
    pub slots: BTreeMap<String, String>,
    #[serde(default)]
    pub meta: Meta,
}

/// A project's palettes and schemes, and the scheme in use.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Palettes {
    /// In order (a desk lays them out so), unique by kind and name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub palettes: Vec<Palette>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub schemes: Vec<Scheme>,
    /// The scheme whose slots are among the colours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheme: Option<String>,
}

/// A change to a project's palettes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PaletteAction {
    /// A new palette, last among them.
    AddPalette { palette: Palette },
    /// The palette `name` of `kind` becomes `palette` (in its place; a new
    /// name renames it, references following).
    ReplacePalette { kind: PaletteKind, name: String, palette: Palette },
    /// Renamed; splits and scheme slots that name it follow.
    RenamePalette { kind: PaletteKind, name: String, to: String },
    /// Gone; refused while a split or a scheme's slot names it.
    RemovePalette { kind: PaletteKind, name: String },
    /// Its about, tags and folder.
    SetPaletteMeta { kind: PaletteKind, name: String, meta: Meta },
    /// A new scheme.
    AddScheme { scheme: Scheme },
    /// Slot `slot` of scheme `scheme` names colour palette `colour`; none:
    /// the slot goes.
    SetSchemeSlot {
        scheme: String,
        slot: String,
        colour: Option<String>,
    },
    /// Gone (no longer in use, if it was).
    RemoveScheme { name: String },
    /// The scheme whose slots are among the colours; none: no scheme.
    SetScheme { scheme: Option<String> },
}

/// Why a palette action was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum PaletteError {
    #[error("there's no {kind:?} palette {name}")]
    Unknown { kind: PaletteKind, name: String },
    #[error("there's already a {kind:?} palette {name}")]
    Duplicate { kind: PaletteKind, name: String },
    #[error("{name} is a {got:?} palette, not a {expected:?} one")]
    WrongKind {
        name: String,
        expected: PaletteKind,
        got: PaletteKind,
    },
    #[error("{name} is named by {by:?}: change those first")]
    StillUsed { name: String, by: Vec<String> },
    #[error("there's no scheme {name}")]
    UnknownScheme { name: String },
    #[error("there's already a scheme {name}")]
    DuplicateScheme { name: String },
    #[error("{name}: {why}")]
    BadBody { name: String, why: String },
    #[error("a palette or a scheme needs a name")]
    NoName,
}

/// A colour component or a level: finite, 0 to 1.
fn unit(value: f32) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

impl Palettes {
    /// The palette `name` of `kind`.
    #[must_use]
    pub fn get(&self, kind: PaletteKind, name: &str) -> Option<&Palette> {
        self.palettes.iter().find(|p| p.kind() == kind && p.name == name)
    }

    /// The palette a reference names.
    #[must_use]
    pub fn find(&self, by: &PaletteRef) -> Option<&Palette> {
        self.get(by.kind, &by.name)
    }

    #[must_use]
    pub fn scheme_named(&self, name: &str) -> Option<&Scheme> {
        self.schemes.iter().find(|s| s.name == name)
    }

    /// The colour `name` makes: a colour palette's, else the scheme in
    /// use's slot of that name (its palette's colour). A split, or a name
    /// that's neither, makes none.
    #[must_use]
    pub fn colour(&self, name: &str) -> Option<Colour> {
        let direct = |name: &str| match self.get(PaletteKind::Colour, name).map(|p| &p.body) {
            Some(Body::Colour(colour)) => Some(colour.clone()),
            _ => None,
        };
        direct(name).or_else(|| {
            let scheme = self.scheme_named(self.scheme.as_deref()?)?;
            direct(scheme.slots.get(name)?)
        })
    }

    /// Who names colour palette `name`: splits (`split <name>`) and scheme
    /// slots (`scheme <name>: <slot>`).
    #[must_use]
    pub fn referrers(&self, name: &str) -> Vec<String> {
        let mut by: Vec<String> = self
            .palettes
            .iter()
            .filter(|p| matches!(&p.body, Body::Split(split) if split.colours.iter().any(|c| c == name)))
            .map(|p| format!("split {}", p.name))
            .collect();
        for scheme in &self.schemes {
            by.extend(
                scheme
                    .slots
                    .iter()
                    .filter(|(_, colour)| *colour == name)
                    .map(|(slot, _)| format!("scheme {}: {slot}", scheme.name)),
            );
        }
        by
    }

    fn checked(palette: &Palette) -> Result<(), PaletteError> {
        if palette.name.trim().is_empty() {
            return Err(PaletteError::NoName);
        }
        let bad = |why: &str| {
            Err(PaletteError::BadBody {
                name: palette.name.clone(),
                why: why.to_string(),
            })
        };
        match &palette.body {
            Body::Colour(c) if ![c.red, c.green, c.blue].into_iter().all(unit) => bad("a colour's red, green and blue are 0 to 1"),
            Body::Colour(c) if c.quality.is_some_and(|q| !unit(q)) => bad("a colour's quality is 0 to 1"),
            Body::Split(split) if split.colours.is_empty() => bad("a split holds at least one colour"),
            Body::Split(split) if split.colours.iter().any(|c| *c == palette.name) => bad("a split can't name itself"),
            Body::Position(Position::FocusPoint { x, y, z } | Position::Direction { x, y, z })
                if ![x, y, z].iter().all(|v| v.is_finite()) =>
            {
                bad("a position's coordinates are finite")
            }
            Body::Position(Position::Direction { x, y, z }) if *x == 0.0 && *y == 0.0 && *z == 0.0 => bad("a direction can't be nowhere"),
            Body::Position(Position::PanTilt { pan, tilt }) if !pan.is_finite() || !tilt.is_finite() => bad("pan and tilt are finite"),
            Body::Beam(beam) if !beam.values.iter().all(|(_, v)| unit(*v)) => bad("a beam's values are 0 to 1"),
            Body::Intensity(i) if !unit(i.level) => bad("a level is 0 to 1"),
            Body::Fx(fx) if fx.effect.trim().is_empty() => bad("an FX names its effect"),
            Body::Fx(fx) if fx.bars.is_some_and(|bars| !(bars.is_finite() && bars > 0.0)) => bad("an FX's bars are more than 0"),
            _ => Ok(()),
        }
    }

    fn index(&self, kind: PaletteKind, name: &str) -> Result<usize, PaletteError> {
        self.palettes
            .iter()
            .position(|p| p.kind() == kind && p.name == name)
            .ok_or_else(|| PaletteError::Unknown {
                kind,
                name: name.to_string(),
            })
    }

    /// Every reference to colour palette `from` renamed to `to`.
    fn rename_references(&mut self, from: &str, to: &str) {
        for palette in &mut self.palettes {
            if let Body::Split(split) = &mut palette.body {
                for colour in split.colours.iter_mut().filter(|c| *c == from) {
                    *colour = to.to_string();
                }
            }
        }
        for scheme in &mut self.schemes {
            for colour in scheme.slots.values_mut().filter(|c| *c == from) {
                *colour = to.to_string();
            }
        }
    }

    /// What `action` makes of these palettes, or why it's refused.
    ///
    /// # Errors
    /// [`PaletteError`]: an unknown palette or scheme, a name taken in its
    /// kind, a body of another kind than the one replaced or out of range,
    /// a colour palette still named by a split or a scheme's slot.
    pub fn apply(&self, action: &PaletteAction) -> Result<Palettes, PaletteError> {
        let mut next = self.clone();
        match action {
            PaletteAction::AddPalette { palette } => {
                Palettes::checked(palette)?;
                if self.get(palette.kind(), &palette.name).is_some() {
                    return Err(PaletteError::Duplicate {
                        kind: palette.kind(),
                        name: palette.name.clone(),
                    });
                }
                next.palettes.push(palette.clone());
            }
            PaletteAction::ReplacePalette { kind, name, palette } => {
                let at = self.index(*kind, name)?;
                Palettes::checked(palette)?;
                if palette.kind() != *kind {
                    return Err(PaletteError::WrongKind {
                        name: palette.name.clone(),
                        expected: *kind,
                        got: palette.kind(),
                    });
                }
                if palette.name != *name && self.get(*kind, &palette.name).is_some() {
                    return Err(PaletteError::Duplicate {
                        kind: *kind,
                        name: palette.name.clone(),
                    });
                }
                next.palettes[at] = palette.clone();
                if palette.name != *name && *kind == PaletteKind::Colour {
                    next.rename_references(name, &palette.name);
                }
            }
            PaletteAction::RenamePalette { kind, name, to } => {
                let at = self.index(*kind, name)?;
                if to.trim().is_empty() {
                    return Err(PaletteError::NoName);
                }
                if to != name && self.get(*kind, to).is_some() {
                    return Err(PaletteError::Duplicate {
                        kind: *kind,
                        name: to.clone(),
                    });
                }
                next.palettes[at].name = to.clone();
                if *kind == PaletteKind::Colour {
                    next.rename_references(name, to);
                }
            }
            PaletteAction::RemovePalette { kind, name } => {
                let at = self.index(*kind, name)?;
                if *kind == PaletteKind::Colour {
                    let by = self
                        .referrers(name)
                        .into_iter()
                        .filter(|by| *by != format!("split {name}"))
                        .collect::<Vec<_>>();
                    if !by.is_empty() {
                        return Err(PaletteError::StillUsed { name: name.clone(), by });
                    }
                }
                next.palettes.remove(at);
            }
            PaletteAction::SetPaletteMeta { kind, name, meta } => {
                let at = self.index(*kind, name)?;
                next.palettes[at].meta = meta.clone();
            }
            PaletteAction::AddScheme { scheme } => {
                if scheme.name.trim().is_empty() {
                    return Err(PaletteError::NoName);
                }
                if self.scheme_named(&scheme.name).is_some() {
                    return Err(PaletteError::DuplicateScheme { name: scheme.name.clone() });
                }
                for colour in scheme.slots.values() {
                    self.colour_palette(colour)?;
                }
                next.schemes.push(scheme.clone());
            }
            PaletteAction::SetSchemeSlot { scheme, slot, colour } => {
                let at = self
                    .schemes
                    .iter()
                    .position(|s| s.name == *scheme)
                    .ok_or_else(|| PaletteError::UnknownScheme { name: scheme.clone() })?;
                match colour {
                    Some(colour) => {
                        self.colour_palette(colour)?;
                        next.schemes[at].slots.insert(slot.clone(), colour.clone());
                    }
                    None => {
                        next.schemes[at].slots.remove(slot);
                    }
                }
            }
            PaletteAction::RemoveScheme { name } => {
                let at = self
                    .schemes
                    .iter()
                    .position(|s| s.name == *name)
                    .ok_or_else(|| PaletteError::UnknownScheme { name: name.clone() })?;
                next.schemes.remove(at);
                if next.scheme.as_deref() == Some(name.as_str()) {
                    next.scheme = None;
                }
            }
            PaletteAction::SetScheme { scheme } => {
                if let Some(name) = scheme
                    && self.scheme_named(name).is_none()
                {
                    return Err(PaletteError::UnknownScheme { name: name.clone() });
                }
                next.scheme = scheme.clone();
            }
        }
        Ok(next)
    }

    /// Colour palette `name` (a split is one too), or why not.
    fn colour_palette(&self, name: &str) -> Result<&Palette, PaletteError> {
        match self.palettes.iter().find(|p| p.name == name) {
            Some(palette) if palette.kind() == PaletteKind::Colour => Ok(palette),
            Some(palette) => Err(PaletteError::WrongKind {
                name: name.to_string(),
                expected: PaletteKind::Colour,
                got: palette.kind(),
            }),
            None => Err(PaletteError::Unknown {
                kind: PaletteKind::Colour,
                name: name.to_string(),
            }),
        }
    }

    /// The actions that make these palettes from none.
    #[must_use]
    pub fn actions(&self) -> Vec<PaletteAction> {
        Palettes::default().actions_to(self)
    }

    /// The actions that take these palettes to `to`, each one this rule
    /// accepts in turn. Palettes alike from the first (same order, same
    /// content) stay; the rest go (splits before the colours they name) and
    /// `to`'s come, in its order. Schemes, which name colours, go
    /// first and come back last whenever a palette or a scheme changes;
    /// then the scheme in use.
    #[must_use]
    pub fn actions_to(&self, to: &Palettes) -> Vec<PaletteAction> {
        let mut out = Vec::new();
        if self == to {
            return out;
        }
        let mut keep = self
            .palettes
            .iter()
            .zip(&to.palettes)
            .take_while(|(mine, theirs)| mine == theirs)
            .count();
        // A kept split naming a colour that goes would block its going.
        let names_going = |keep: usize| {
            let going: Vec<&str> = self.palettes[keep..]
                .iter()
                .filter(|p| p.kind() == PaletteKind::Colour)
                .map(|p| p.name.as_str())
                .collect();
            self.palettes[..keep]
                .iter()
                .any(|p| matches!(&p.body, Body::Split(split) if split.colours.iter().any(|c| going.contains(&c.as_str()))))
        };
        if names_going(keep) {
            keep = 0;
        }
        let palettes_change = keep < self.palettes.len() || keep < to.palettes.len();
        let schemes_change = palettes_change || self.schemes != to.schemes;
        let mut in_use = self.scheme.clone();
        if in_use.is_some() && (schemes_change || in_use != to.scheme) {
            out.push(PaletteAction::SetScheme { scheme: None });
            in_use = None;
        }
        if schemes_change {
            out.extend(
                self.schemes
                    .iter()
                    .map(|scheme| PaletteAction::RemoveScheme { name: scheme.name.clone() }),
            );
        }
        let going = &self.palettes[keep..];
        let split = |p: &&Palette| matches!(p.body, Body::Split(_));
        for palette in going.iter().filter(split).chain(going.iter().filter(|p| !split(p))) {
            out.push(PaletteAction::RemovePalette {
                kind: palette.kind(),
                name: palette.name.clone(),
            });
        }
        // In `to`'s order: a split may name a colour added after it.
        out.extend(
            to.palettes[keep..]
                .iter()
                .map(|palette| PaletteAction::AddPalette { palette: palette.clone() }),
        );
        if schemes_change {
            out.extend(to.schemes.iter().map(|scheme| PaletteAction::AddScheme { scheme: scheme.clone() }));
        }
        if to.scheme != in_use {
            out.push(PaletteAction::SetScheme { scheme: to.scheme.clone() });
        }
        out
    }
}

/// The JSON Schema of [`PaletteAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(PaletteAction)
}
