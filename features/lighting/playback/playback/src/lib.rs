//! **The desk and its presses** (#1149 step 2, the column part of #871's
//! playback): a show's control surface as data, and the rule for pressing
//! it. The timeline, a generated show and (later) live auto-busk don't
//! write lights: they select entries and set their parameters, as a hand
//! does, and the evaluator turns what's selected into frames (step 3).
//!
//! - A [`Column`] is one target × one attribute [`Family`] (front colour,
//!   wall FX, movers position…) holding its [`Entry`]s: palettes, a scene,
//!   an explicit off, or nothing (a button for the automation). An
//!   [`Exclusive::One`] column has at most one live entry; its [`Tier`]
//!   (look, pin, hit) says what it overrides.
//! - [`Desk`]: the columns, in order, as the show keeps them
//!   ([`DeskAction`], `desk.*`: added, changed, removed, undone).
//! - [`Live`]: what's selected and with what parameters, who chose it
//!   ([`Owner`]), whether a hand holds it ([`PlaybackAction`],
//!   `playback.*`: the engine's, never stored in the document).
//!
//! The rules ([`Desk::apply`], [`Live::apply`]): names unique (a column in
//! the desk, an entry in its column); an entry's palette is of its
//! column's family (a hit holds no position: on release everything returns
//! to the look, movers where they were); a flash entry is held, never
//! selected; a selected entry in an exclusive column releases the others,
//! and one that `releases_all` releases every column but the protected.
//!
//! **The override rule** (#1149 step 5, the owner's): the timeline's
//! presses own a column ([`Owner::Timeline`]) until someone else selects on
//! it. A hand's select then holds from when it was pressed
//! ([`ColumnState::since`]) until the column's next clip on the timeline;
//! where the timeline has no next clip for it, for [`HOLD_BARS`] bars; with
//! the column locked ([`PlaybackAction::LockColumn`]), until it's released.
//! A column no lane of the timeline plays is the hand's until released:
//! there's nothing to give it back to. A release gives it back at once.
//! The desk evaluator (`desk-items`) plays the rule.
//!
//! **A fixture under test** ([`Tests`], [`PlaybackAction::TestFixture`],
//! [`PlaybackAction::ReleaseTest`]): one fixture's channels held at raw
//! values (by attribute, and by byte where a channel is set by hand)
//! above everything the show and the desk send, until it's released, so
//! the light and the stage drawn from the same bytes can be compared. The
//! engine lays them over the frame the outlet hands out; the rule here is
//! what's held.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod energy;
mod looks;
#[cfg(test)]
mod tests;

pub use energy::{EnergyStep, FIRST_STEP_AT, Span, evenly, intensity, tween};
pub use looks::{CellColumn, ColourPreset, ENERGIES, EffectTags, Focus, FxKind, FxOverride, FxTags, LiveFx, Look, LookCell, LookId};

use alloc::{
    collections::BTreeMap,
    string::{String, ToString},
    vec::Vec,
};

use fixture::{Attribute, ChanId};
use palette::{PaletteKind, PaletteRef, Target};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A column, by number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct ColumnId(pub u32);

/// An entry of a column, by number (unique within its column).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct EntryId(pub u32);

/// What a column's entries set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    Colour,
    Intensity,
    Fx,
    Position,
    Beam,
    /// Anything a special does (a zone, the hazer): any palette or scene.
    Special,
    /// One-shots over everything: colour and intensity only, never a
    /// position, so release returns to the look and movers stay put. A
    /// scene too: a colour at a level flashed together (a colour alone
    /// on a dark RGB group flashes nothing); one with a position breaks
    /// the rule, so a hit's scene holds colour and level.
    Hit,
    /// Whole looks: scenes (or off); one that releases all is a section's base.
    Look,
    /// The automation's own buttons: entries that hold no light.
    Auto,
}

impl Family {
    /// Whether a palette of `kind` may be an entry of a column of this family.
    #[must_use]
    pub fn takes(self, kind: PaletteKind) -> bool {
        match self {
            Family::Colour => kind == PaletteKind::Colour,
            Family::Intensity => kind == PaletteKind::Intensity,
            Family::Fx => kind == PaletteKind::Fx,
            Family::Position => kind == PaletteKind::Position,
            Family::Beam => kind == PaletteKind::Beam,
            Family::Special => true,
            Family::Hit => matches!(kind, PaletteKind::Colour | PaletteKind::Intensity | PaletteKind::Fx),
            Family::Look | Family::Auto => false,
        }
    }
}

/// How many of a column's entries may be live at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Exclusive {
    /// One: selecting an entry releases the one before (a desk's column).
    #[default]
    One,
    /// Any number (specials, zones, hits): they stack.
    Any,
}

/// What a column overrides: a column takes an attribute only from one at
/// its tier or below.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// The looks: the columns a show is built from.
    #[default]
    Look,
    /// What a person pins over them (a zone, a soloist's spot, "front
    /// never dark"): never changed by automation.
    Pin,
    /// Hits and overrides, over everything.
    Hit,
}

/// What an entry plays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "content", rename_all = "snake_case")]
pub enum Content {
    /// A palette, on the column's target.
    Palette { palette: PaletteRef },
    /// A scene of the show's library by name (a look, a song's layer).
    Scene { scene: String },
    /// The column's family put to its rest (dark, no FX, home): the
    /// explicit OFF or FULL a column needs to be busked.
    Off,
    /// No light: a button for the automation (AUTO, NEXT SECTION…).
    Nothing,
}

/// Held or toggled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Selected, it stays until something else is (or it's released).
    #[default]
    Latch,
    /// Live only while held (a blinder, a strobe): never selected.
    Flash,
}

/// One button of a column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Entry {
    pub id: EntryId,
    pub name: String,
    pub content: Content,
    #[serde(default)]
    pub mode: Mode,
    /// Selecting it releases every other column but the protected ones (a
    /// blackout, walk-in, bows).
    #[serde(default)]
    pub releases_all: bool,
    /// What it means live (`hit`, `build`, `stop`, `final`, `big`…): the
    /// live FX palettes select by them ([`Desk::fx_tags`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

/// One target × one attribute family, holding its entries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Column {
    pub id: ColumnId,
    pub name: String,
    /// Who its entries play on; none for looks and the automation's
    /// buttons (a scene names its own targets).
    #[serde(default)]
    pub target: Option<Target>,
    pub family: Family,
    #[serde(default)]
    pub exclusive: Exclusive,
    #[serde(default)]
    pub tier: Tier,
    /// A release of everything leaves it as it is (the automation's
    /// buttons, zones, "hazer off").
    #[serde(default)]
    pub protected: bool,
    #[serde(default)]
    pub entries: Vec<Entry>,
}

impl Column {
    /// A column with no entries, exclusive, at the look tier.
    #[must_use]
    pub fn new(id: ColumnId, name: impl Into<String>, target: Option<Target>, family: Family) -> Column {
        Column {
            id,
            name: name.into(),
            target,
            family,
            exclusive: Exclusive::One,
            tier: Tier::Look,
            protected: false,
            entries: Vec::new(),
        }
    }

    #[must_use]
    pub fn entry(&self, id: EntryId) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }
}

/// A show's desk: its columns, in order, and its saved looks.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Desk {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<Column>,
    /// Its dynamic looks ([`Look`]), in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub looks: Vec<Look>,
    /// Its energy levels, calmest first; none: [`ENERGIES`]
    /// ([`Desk::energy_levels`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub energies: Vec<String>,
    /// The live FX palettes, one a kind at most ([`Desk::effective_fx`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub live_fx: Vec<LiveFx>,
    /// Library effects' tags, as the show keeps them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effect_tags: Vec<EffectTags>,
    /// The colour presets, in order; none: made from the palettes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<ColourPreset>,
    /// The song's Ignition plan (docs/ignition/layers.md, "The plan"): its
    /// JSON, `ignition_library::Plan`; empty: none. The busk's Plan mode
    /// plays it: section by section, the same presses a person makes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub plan: String,
    /// The song's intent cues (docs/ignition/layers.md, "Intent cues"): its
    /// JSON, `ignition_library::Cues`; empty: none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cues: String,
}

/// A column's fields besides its entries, changed together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ColumnFields {
    pub name: String,
    #[serde(default)]
    pub target: Option<Target>,
    pub family: Family,
    #[serde(default)]
    pub exclusive: Exclusive,
    #[serde(default)]
    pub tier: Tier,
    #[serde(default)]
    pub protected: bool,
}

/// A change to the desk (the show's, stored and undone): `desk.*`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum DeskAction {
    /// A column, at `index` among them (last when past the end).
    AddColumn { column: Column, index: usize },
    /// Its name, target, family, exclusivity, tier and protection.
    SetColumn { id: ColumnId, fields: ColumnFields },
    /// Gone, with its entries.
    RemoveColumn { id: ColumnId },
    /// To `index` among the columns.
    MoveColumn { id: ColumnId, index: usize },
    /// An entry of `column`, at `index` among its entries.
    AddDeskEntry { column: ColumnId, entry: Entry, index: usize },
    /// Entry `entry.id` of `column` becomes `entry`.
    SetDeskEntry { column: ColumnId, entry: Entry },
    /// Take an entry out of a column.
    RemoveDeskEntry { column: ColumnId, entry: EntryId },
    /// To `index` among its column's entries.
    MoveDeskEntry { column: ColumnId, entry: EntryId, index: usize },
    /// A saved look, at `index` among them (its cells as they are).
    AddLook { look: Look, index: usize },
    /// Rename a look.
    RenameLook { look: LookId, name: String },
    /// Gone, with its cells.
    RemoveLook { look: LookId },
    /// `cell` stored in `look` at its energy and focus, over what was there.
    RecordLookCell { look: LookId, cell: LookCell },
    /// Nothing recorded at `energy` and `focus` (it plays the nearest).
    ClearLookCell { look: LookId, energy: u8, focus: Focus },
    /// The energy levels, calmest first; none: [`ENERGIES`].
    SetEnergies { names: Vec<String> },
    /// The tags the desk's `kind` palette selects.
    SetLiveFx { kind: FxKind, tags: Vec<String> },
    /// The tags `look` adds to the `kind` palette, and those whose
    /// carriers it leaves out.
    SetLookFx {
        look: LookId,
        kind: FxKind,
        #[serde(default)]
        include: Vec<String>,
        #[serde(default)]
        exclude: Vec<String>,
    },
    /// A library effect's tags (none: untagged).
    SetEffectTags { effect: String, tags: Vec<String> },
    /// The colour presets, in order (none: made from the palettes).
    SetColourPresets { presets: Vec<ColourPreset> },
    /// The song's Ignition plan, its JSON (empty: none).
    SetIgnitionPlan { plan: String },
    /// The song's intent cues, their JSON (empty: none).
    SetIgnitionCues { cues: String },
    /// `look`'s energy steps (none: the desk's levels, evenly); cells of a
    /// step gone go with it.
    SetLookSteps { look: LookId, steps: Vec<EnergyStep> },
}

/// Why a desk or playback action was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum PlaybackError {
    #[error("there's no column {column}")]
    UnknownColumn { column: u32 },
    #[error("the show has a desk already: a show is converted to one of its own")]
    HasADesk,
    #[error("column {column} has no entry {entry}")]
    UnknownEntry { column: u32, entry: u32 },
    #[error("there's already a column {column}")]
    ColumnTaken { column: u32 },
    #[error("column {column} already has an entry {entry}")]
    EntryTaken { column: u32, entry: u32 },
    #[error("there's already a column named {name}")]
    DuplicateColumn { name: String },
    #[error("column {column} already has an entry named {name}")]
    DuplicateEntry { column: u32, name: String },
    #[error("a column or an entry needs a name")]
    NoName,
    #[error("a {family:?} column can't hold {what}")]
    WrongContent { family: Family, what: String },
    #[error("entry {entry} of column {column} is a flash: hold it, don't select it")]
    FlashSelected { column: u32, entry: u32 },
    #[error("entry {entry} of column {column} latches: select it, don't flash it")]
    LatchFlashed { column: u32, entry: u32 },
    #[error("a pin column is a hand's: the automation can't change column {column}")]
    PinnedColumn { column: u32 },
    #[error("{param:?} of {value} is outside its range")]
    ParamOutOfRange { param: Param, value: f32 },
    #[error("there's no look {look}")]
    UnknownLook { look: u32 },
    #[error("there's already a look {look}")]
    LookTaken { look: u32 },
    #[error("there's already a look named {name}")]
    DuplicateLook { name: String },
    #[error("look {look} has nothing recorded")]
    LookEmpty { look: u32 },
    #[error("energy step {energy} isn't one of the look's {levels} steps")]
    EnergyOutOfRange { energy: u8, levels: u32 },
    #[error("fixture {chan} can't be tested at {what}: a value is a finite number")]
    TestValue { chan: ChanId, what: String },
}

impl Desk {
    #[must_use]
    pub fn column(&self, id: ColumnId) -> Option<&Column> {
        self.columns.iter().find(|c| c.id == id)
    }

    fn at(&self, id: ColumnId) -> Result<usize, PlaybackError> {
        self.columns
            .iter()
            .position(|c| c.id == id)
            .ok_or(PlaybackError::UnknownColumn { column: id.0 })
    }

    /// Whether `content` may be an entry of a column of `family`.
    fn check_content(family: Family, content: &Content) -> Result<(), PlaybackError> {
        let wrong = |what: &str| {
            Err(PlaybackError::WrongContent {
                family,
                what: what.to_string(),
            })
        };
        match content {
            Content::Palette { palette } if !family.takes(palette.kind) => wrong(&alloc::format!("a {:?} palette", palette.kind)),
            Content::Scene { .. } if !matches!(family, Family::Look | Family::Special | Family::Hit) => wrong("a scene"),
            Content::Nothing if family != Family::Auto => wrong("an entry that holds no light"),
            Content::Off if family == Family::Auto => wrong("an off"),
            _ => Ok(()),
        }
    }

    fn check_entry(column: &Column, entry: &Entry, replacing: Option<EntryId>) -> Result<(), PlaybackError> {
        if entry.name.trim().is_empty() {
            return Err(PlaybackError::NoName);
        }
        Desk::check_content(column.family, &entry.content)?;
        if column.entries.iter().any(|e| Some(e.id) != replacing && e.name == entry.name) {
            return Err(PlaybackError::DuplicateEntry {
                column: column.id.0,
                name: entry.name.clone(),
            });
        }
        Ok(())
    }

    /// What `action` makes of this desk, or why it's refused.
    ///
    /// # Errors
    /// [`PlaybackError`]: an unknown column or entry, an id or name taken,
    /// no name, an entry its column's family can't hold.
    pub fn apply(&self, action: &DeskAction) -> Result<Desk, PlaybackError> {
        let mut next = self.clone();
        match action {
            DeskAction::AddColumn { column, index } => {
                if column.name.trim().is_empty() {
                    return Err(PlaybackError::NoName);
                }
                if self.column(column.id).is_some() {
                    return Err(PlaybackError::ColumnTaken { column: column.id.0 });
                }
                if self.columns.iter().any(|c| c.name == column.name) {
                    return Err(PlaybackError::DuplicateColumn { name: column.name.clone() });
                }
                let mut seen: Vec<EntryId> = Vec::new();
                let mut checking = Column {
                    entries: Vec::new(),
                    ..column.clone()
                };
                for entry in &column.entries {
                    if seen.contains(&entry.id) {
                        return Err(PlaybackError::EntryTaken {
                            column: column.id.0,
                            entry: entry.id.0,
                        });
                    }
                    Desk::check_entry(&checking, entry, None)?;
                    seen.push(entry.id);
                    checking.entries.push(entry.clone());
                }
                next.columns.insert((*index).min(next.columns.len()), column.clone());
            }
            DeskAction::SetColumn { id, fields } => {
                let at = self.at(*id)?;
                if fields.name.trim().is_empty() {
                    return Err(PlaybackError::NoName);
                }
                if self.columns.iter().any(|c| c.id != *id && c.name == fields.name) {
                    return Err(PlaybackError::DuplicateColumn { name: fields.name.clone() });
                }
                for entry in &self.columns[at].entries {
                    Desk::check_content(fields.family, &entry.content)?;
                }
                let column = &mut next.columns[at];
                column.name = fields.name.clone();
                column.target = fields.target.clone();
                column.family = fields.family;
                column.exclusive = fields.exclusive;
                column.tier = fields.tier;
                column.protected = fields.protected;
            }
            DeskAction::RemoveColumn { id } => {
                let at = self.at(*id)?;
                next.columns.remove(at);
            }
            DeskAction::MoveColumn { id, index } => {
                let at = self.at(*id)?;
                let column = next.columns.remove(at);
                let index = (*index).min(next.columns.len());
                next.columns.insert(index, column);
            }
            DeskAction::AddDeskEntry { column, entry, index } => {
                let at = self.at(*column)?;
                let into = &self.columns[at];
                if into.entry(entry.id).is_some() {
                    return Err(PlaybackError::EntryTaken {
                        column: column.0,
                        entry: entry.id.0,
                    });
                }
                Desk::check_entry(into, entry, None)?;
                let entries = &mut next.columns[at].entries;
                entries.insert((*index).min(entries.len()), entry.clone());
            }
            DeskAction::SetDeskEntry { column, entry } => {
                let at = self.at(*column)?;
                let into = &self.columns[at];
                let place = into
                    .entries
                    .iter()
                    .position(|e| e.id == entry.id)
                    .ok_or(PlaybackError::UnknownEntry {
                        column: column.0,
                        entry: entry.id.0,
                    })?;
                Desk::check_entry(into, entry, Some(entry.id))?;
                next.columns[at].entries[place] = entry.clone();
            }
            DeskAction::RemoveDeskEntry { column, entry } => {
                let at = self.at(*column)?;
                let place = self.columns[at]
                    .entries
                    .iter()
                    .position(|e| e.id == *entry)
                    .ok_or(PlaybackError::UnknownEntry {
                        column: column.0,
                        entry: entry.0,
                    })?;
                next.columns[at].entries.remove(place);
            }
            DeskAction::MoveDeskEntry { column, entry, index } => {
                let at = self.at(*column)?;
                let place = self.columns[at]
                    .entries
                    .iter()
                    .position(|e| e.id == *entry)
                    .ok_or(PlaybackError::UnknownEntry {
                        column: column.0,
                        entry: entry.0,
                    })?;
                let entries = &mut next.columns[at].entries;
                let moved = entries.remove(place);
                let index = (*index).min(entries.len());
                entries.insert(index, moved);
            }
            DeskAction::AddLook { .. }
            | DeskAction::RenameLook { .. }
            | DeskAction::RemoveLook { .. }
            | DeskAction::RecordLookCell { .. }
            | DeskAction::ClearLookCell { .. }
            | DeskAction::SetEnergies { .. }
            | DeskAction::SetLiveFx { .. }
            | DeskAction::SetLookFx { .. }
            | DeskAction::SetEffectTags { .. }
            | DeskAction::SetColourPresets { .. }
            | DeskAction::SetLookSteps { .. } => self.apply_look(&mut next, action)?,
            // Kept as given: what writes it reads it first
            // (`ignition_library::Plan`, `Cues`), and a player refuses
            // nothing on reading (a plan that doesn't read plays nothing).
            DeskAction::SetIgnitionPlan { plan } => next.plan = String::from(plan.trim()),
            DeskAction::SetIgnitionCues { cues } => next.cues = String::from(cues.trim()),
        }
        Ok(next)
    }

    /// The actions that make this desk from none.
    #[must_use]
    pub fn actions(&self) -> Vec<DeskAction> {
        Desk::default().actions_to(self)
    }

    /// The actions that take this desk to `to`, each accepted in turn:
    /// columns alike from the first stay; the rest go and `to`'s come, in
    /// its order, whole; then the energy levels and the looks the same way.
    #[must_use]
    pub fn actions_to(&self, to: &Desk) -> Vec<DeskAction> {
        let keep = self.columns.iter().zip(&to.columns).take_while(|(a, b)| a == b).count();
        let mut out: Vec<DeskAction> = self.columns[keep..].iter().map(|c| DeskAction::RemoveColumn { id: c.id }).collect();
        out.extend(to.columns[keep..].iter().enumerate().map(|(n, column)| DeskAction::AddColumn {
            column: column.clone(),
            index: keep + n,
        }));
        out.extend(self.look_actions_to(to));
        out
    }

    /// Nothing on it: no column, no look, the levels as they come.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.columns.is_empty()
            && self.looks.is_empty()
            && self.energies.is_empty()
            && self.live_fx.is_empty()
            && self.effect_tags.is_empty()
            && self.presets.is_empty()
            && self.plan.is_empty()
            && self.cues.is_empty()
    }
}

/// A live entry's parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Param {
    /// Its intensity, 0 to 1.
    Level,
    /// Its speed against the tempo: 1 as written, ½ half time, 2 double
    /// (an eighth to eight).
    Rate,
    /// How far an effect spreads or swings, 0 to 1.
    Size,
    /// Its spread across the target, degrees (0 to 360).
    Phase,
    /// How long it fades in when selected, seconds (0 to 60).
    Fade,
}

impl Param {
    /// Whether `value` is in its range.
    #[must_use]
    pub fn holds(self, value: f32) -> bool {
        value.is_finite()
            && match self {
                Param::Level | Param::Size => (0.0..=1.0).contains(&value),
                Param::Rate => (0.125..=8.0).contains(&value),
                Param::Phase => (0.0..=360.0).contains(&value),
                Param::Fade => (0.0..=60.0).contains(&value),
            }
    }
}

/// A live entry's parameters, as set.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Params {
    pub level: f32,
    pub rate: f32,
    pub size: f32,
    pub phase: f32,
    pub fade: f32,
}

impl Default for Params {
    fn default() -> Params {
        Params {
            level: 1.0,
            rate: 1.0,
            size: 1.0,
            phase: 0.0,
            fade: 0.0,
        }
    }
}

impl Params {
    fn set(&mut self, param: Param, value: f32) {
        match param {
            Param::Level => self.level = value,
            Param::Rate => self.rate = value,
            Param::Size => self.size = value,
            Param::Phase => self.phase = value,
            Param::Fade => self.fade = value,
        }
    }
}

/// How long a hand's select holds a column the timeline plays when the
/// timeline has no next clip for it, in bars (the owner's choice).
pub const HOLD_BARS: i32 = 16;

/// Who chose what a column plays.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "owner", rename_all = "snake_case")]
pub enum Owner {
    /// The lighting items at the playhead (derived each frame; step 4).
    #[default]
    Timeline,
    /// Live auto-busk.
    Auto,
    /// A person, by name.
    Hand { by: String },
}

/// One column, live.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct ColumnState {
    /// Its entries selected, in the order selected (at most one in an
    /// exclusive column).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub live: Vec<EntryId>,
    /// Flash entries held down now.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<EntryId>,
    pub params: Params,
    pub owner: Owner,
    /// A hand's hold that the next clip doesn't take back (#1149's lock).
    #[serde(default)]
    pub locked: bool,
    /// When its owner last took it, in seconds of the timeline: where the
    /// hold of the override rule starts. None while the timeline owns it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<f64>,
    /// What it fades from, the oldest first: what a hand had on it when it
    /// was taken again, and what that was still fading from. Empty for a
    /// column that cuts, or that was the timeline's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leaving: Vec<Leaving>,
    /// It has come in already: its fade doesn't run (again) from `since`.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub arrived: bool,
    /// When its held entries last went down, in seconds of the timeline:
    /// where a flashed one-shot starts. None while nothing is held.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flashed: Option<f64>,
    /// When each entry and effect held now went down, where it isn't
    /// `flashed`: a hit tapped beside a build held doesn't start it again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub downs: Vec<(Flashed, f64)>,
    /// Library effects flashed over it now, by name
    /// ([`PlaybackAction::FlashEffect`]), from `flashed`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<String>,
    /// Library effects let go, each with when, in seconds of the timeline,
    /// and the level it was held at: a hit held stays at its peak, and let go plays its fall-away from
    /// there (owner, 2026-12-15).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub released: Vec<(String, f64, f32)>,
}

/// One thing flashed on a column ([`ColumnState::downs`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Flashed {
    Entry(EntryId),
    Effect(String),
}

/// What a column played before it was taken again ([`ColumnState::leaving`]).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Leaving {
    pub live: Vec<EntryId>,
    pub params: Params,
    /// Where it was taken, seconds of the timeline.
    pub since: f64,
    /// Seconds it was fading in over from there; 0: it was in.
    pub fade: f64,
}

/// How many takes a column fades from at once: one more, and the oldest goes.
pub const LEAVING: usize = 3;

impl ColumnState {
    /// `what` goes down at `since`; `None`: it's let go. What else is held
    /// keeps the time it went down at.
    fn goes_down(&mut self, what: &Flashed, since: Option<f64>) {
        self.downs.retain(|(held, _)| held != what);
        let Some(since) = since else { return };
        self.downs.push((what.clone(), since));
        self.flashed = Some(since);
    }

    /// When `what` went down, held now.
    #[must_use]
    pub fn down_since(&self, what: &Flashed) -> Option<f64> {
        let down = self.downs.iter().find(|(held, _)| held == what);
        down.map(|(_, at)| *at).or(self.flashed)
    }

    /// What the next thing selected on it at `at` fades in over.
    fn left(&self, at: Option<f64>) -> Vec<Leaving> {
        let (Some(at), Some(since)) = (at, self.since) else {
            return Vec::new();
        };
        if self.owner == Owner::Timeline || self.live.is_empty() {
            return Vec::new();
        }
        let fade = f64::from(self.params.fade).max(0.0);
        let coming = !self.arrived && (since..since + fade).contains(&at);
        let mut left = if coming { self.leaving.clone() } else { Vec::new() };
        left.push(Leaving {
            live: self.live.clone(),
            params: self.params,
            since,
            fade: if coming { fade } else { 0.0 },
        });
        if left.len() > LEAVING {
            left.remove(0);
            left[0].fade = 0.0;
        }
        left
    }

    /// Whether it has been in since before `at`, its fade over.
    #[must_use]
    pub fn is_in(&self, at: f64) -> bool {
        self.since.is_some_and(|since| at >= since + f64::from(self.params.fade).max(0.0))
    }

    /// In already: held from `at`, with no fade to run.
    pub fn arrive(&mut self, at: f64) {
        self.since = Some(at);
        self.leaving.clear();
        self.arrived = true;
    }
}

/// Every column, live: what's selected, by whom, with what; and the
/// busk's masters over all of it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Live {
    #[serde(default)]
    pub columns: BTreeMap<ColumnId, ColumnState>,
    #[serde(default, skip_serializing_if = "Masters::is_full")]
    pub masters: Masters,
    /// A hold over the programmed show (Walk-in, Blue Out, Black Out): the
    /// show plays on underneath, unheard, and the desk alone is seen, until
    /// the hold is let go ([`PlaybackAction::HoldOverShow`]).
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub over_show: bool,
    /// The lights taken off the show by hand (desync): the show plays on
    /// underneath, unseen, and the desk alone drives the lights, until
    /// synced again ([`PlaybackAction::SetManual`]), when the show is
    /// crossfaded back in where the playhead is. Apart from the holds.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub manual: bool,
}

impl Live {
    /// This state as `now`, another desk or `was` edited, has it: each column
    /// and entry the one that's the same there, by its number, else by its
    /// name. What has none isn't pressed any more; nothing else is in its
    /// place because it has its number.
    #[must_use]
    pub fn onto(&self, was: &Desk, now: &Desk) -> Live {
        let mut columns: BTreeMap<ColumnId, ColumnState> = BTreeMap::new();
        for (id, state) in &self.columns {
            let Some(from) = was.column(*id) else { continue };
            let same = |column: &&Column| column.name == from.name;
            // Renamed: the same but for its name, which is a new one. (Every
            // group's level column has the same entries.)
            let renamed = |column: &&Column| {
                let as_it_was = column.family == from.family && column.target == from.target && column.entries == from.entries;
                as_it_was && !was.columns.iter().any(|other| other.name == column.name)
            };
            let named = || now.columns.iter().find(same);
            let there = now
                .column(*id)
                .filter(same)
                .or_else(named)
                .or_else(|| now.column(*id).filter(renamed));
            let Some(to) = there else { continue };
            // One entry renamed: the same by what it plays. (On another song's
            // desk the same palette number is another palette.)
            let changed = from.entries.iter().zip(&to.entries).filter(|(a, b)| a != b).count();
            let edited = from.entries.len() == to.entries.len() && changed == 1;
            let entry = |id: &EntryId| {
                let from = from.entry(*id)?;
                let same = |entry: &&Entry| entry.mode == from.mode && entry.name == from.name;
                let named = || to.entries.iter().find(same);
                let renamed = || {
                    to.entry(*id)
                        .filter(|entry| edited && entry.mode == from.mode && entry.content == from.content)
                };
                to.entry(*id).filter(same).or_else(named).or_else(renamed).map(|entry| entry.id)
            };
            let entries = |ids: &[EntryId]| ids.iter().filter_map(entry).collect::<Vec<_>>();
            let mut next = ColumnState {
                live: entries(&state.live),
                held: entries(&state.held),
                leaving: state
                    .leaving
                    .iter()
                    .map(|left| Leaving {
                        live: entries(&left.live),
                        ..left.clone()
                    })
                    .filter(|left| !left.live.is_empty())
                    .collect(),
                downs: state
                    .downs
                    .iter()
                    .filter_map(|(what, at)| match what {
                        Flashed::Entry(id) => Some((Flashed::Entry(entry(id)?), *at)),
                        Flashed::Effect(_) => Some((what.clone(), *at)),
                    })
                    .collect(),
                ..state.clone()
            };
            if next.live.is_empty() && !state.live.is_empty() {
                // Nobody has it: the song's presses play on it.
                (next.owner, next.since, next.locked) = (Owner::default(), None, false);
            }
            if next.held.is_empty() && next.effects.is_empty() {
                next.flashed = None;
                next.downs.clear();
            }
            columns.entry(to.id).or_insert(next);
        }
        Live { columns, ..self.clone() }
    }

    /// Whether the programmed show is seen: no hold over it, not manual.
    #[must_use]
    pub fn show_seen(&self) -> bool {
        !self.over_show && !self.manual
    }
}

/// The busk's masters: the grand master (every intensity, the timeline's
/// too, scaled as it leaves), and every desk effect's size and speed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Masters {
    /// 0 to 1.
    pub intensity: f32,
    /// 0 to 1: how much of each effect shows.
    pub fx_size: f32,
    /// A quarter to four times its rate.
    pub fx_speed: f32,
}

impl Default for Masters {
    fn default() -> Masters {
        Masters {
            intensity: 1.0,
            fx_size: 1.0,
            fx_speed: 1.0,
        }
    }
}

impl Masters {
    /// All at full, as nothing set them.
    #[must_use]
    pub fn is_full(&self) -> bool {
        *self == Masters::default()
    }

    /// Whether each is in its range.
    #[must_use]
    pub fn holds(&self) -> bool {
        (0.0..=1.0).contains(&self.intensity) && (0.0..=1.0).contains(&self.fx_size) && (0.25..=4.0).contains(&self.fx_speed)
    }
}

/// How long a resync crossfades the show back in, seconds
/// ([`PlaybackAction::SetManual`]).
pub const RESYNC_SECONDS: f32 = 0.5;

/// A press on the desk (the engine's, not the document's): `playback.*`.
/// Each says who presses ([`Owner`]); a person's press takes the column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PlaybackAction {
    /// `entry` of `column` live (in an exclusive column, alone): the same
    /// press twice is the same state.
    SelectEntry { column: ColumnId, entry: EntryId },
    /// Nothing of `column` live, and its hold let go.
    ReleaseColumn { column: ColumnId },
    /// A flash entry held (`down`) or let go.
    FlashEntry { column: ColumnId, entry: EntryId, down: bool },
    /// Library effect `effect` flashed over `column` (`down`) or let go:
    /// a busk one-shot the column has no entry for, played from when it
    /// went down, the desk unchanged (no entry added, nothing to save) and
    /// the column's owner untouched.
    FlashEffect { column: ColumnId, effect: String, down: bool },
    /// One parameter of `column`'s live entries.
    SetColumnParam { column: ColumnId, param: Param, value: f32 },
    /// Whether a hand's hold of `column` outlasts the next clip.
    LockColumn { column: ColumnId, on: bool },
    /// Every column but the protected released.
    ReleaseAll,
    /// The desk alone over the programmed show (`on`), or the show seen
    /// again under it: what a hold (Walk-in, Blue Out, Black Out) takes.
    /// The show plays on underneath either way.
    HoldOverShow { on: bool },
    /// The lights by hand alone, off the show (`on`: desync), or synced to
    /// it again (`off`: the show crossfaded back in where the playhead is,
    /// over [`RESYNC_SECONDS`]). The show plays on underneath either way.
    SetManual { on: bool },
    /// Saved look `look` played at `energy` on its fader (0 to 1) and
    /// `focus`: every column but the protected released, the recorded
    /// cells either side tweened ([`tween`]) and played.
    RecallLook {
        look: LookId,
        energy: f32,
        /// The focus fader, 0 (dark) to 1 (all): [`Focus::at`].
        #[serde(default = "full")]
        focus: f32,
        /// Seconds each of its columns fades in over, over the cell's own.
        #[serde(default)]
        fade: Option<f32>,
        /// Columns the recall leaves as they are, rather than letting them
        /// go: a layer laid over the look (the busk's focus layer) that an
        /// energy move keeps live, with no frame between without it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        keep: Vec<ColumnId>,
    },
    /// The busk's masters, each that's given ([`Masters`]).
    SetMasters {
        #[serde(default)]
        intensity: Option<f32>,
        #[serde(default)]
        fx_size: Option<f32>,
        #[serde(default)]
        fx_speed: Option<f32>,
    },
    /// The whole stage held as it is now, every fixture's bytes as last
    /// sent (strobes closed), its intensity scaled by `level` (0: dark, 1:
    /// as it was); pressed again, the same snapshot at the new level. None:
    /// let go, everything as the show and the desk have it (nothing under
    /// it changed). STOP, STOP GROOVE's ringing decay. The engine's, laid
    /// over the outlet as a fixture under test is.
    Freeze {
        #[serde(default)]
        level: Option<f32>,
    },
    /// Fixture `chan` held at `values` (an attribute at its value, as a
    /// cue writes it: 0 to 1, pan and tilt in degrees) and `raw` (a
    /// channel's offset from its address at a byte, over its attribute's)
    /// above the show, until released. Each press says the whole of what's
    /// held: it replaces the one before.
    TestFixture {
        chan: ChanId,
        #[serde(default)]
        values: Vec<(Attribute, f32)>,
        #[serde(default)]
        raw: Vec<(u16, u8)>,
    },
    /// Fixture `chan` given back to the show; none: every fixture under test.
    ReleaseTest {
        #[serde(default)]
        chan: Option<ChanId>,
    },
}

/// One fixture under test: what it's held at.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct FixtureTest {
    /// Each attribute's value, as a cue writes it.
    #[serde(default)]
    pub values: Vec<(Attribute, f32)>,
    /// A channel's byte by its offset from the fixture's address, over
    /// whatever its attribute's value makes it.
    #[serde(default)]
    pub raw: Vec<(u16, u8)>,
}

/// Every fixture under test, by number: the engine's, never stored.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Tests {
    #[serde(default)]
    pub fixtures: BTreeMap<ChanId, FixtureTest>,
}

impl Tests {
    /// What `action` makes of the fixtures under test; a desk press leaves
    /// them as they are.
    ///
    /// # Errors
    /// [`PlaybackError::TestValue`] for a value that isn't a finite number.
    pub fn apply(&self, action: &PlaybackAction) -> Result<Tests, PlaybackError> {
        let mut next = self.clone();
        match action {
            PlaybackAction::TestFixture { chan, values, raw } => {
                if let Some((attr, value)) = values.iter().find(|(_, value)| !value.is_finite()) {
                    return Err(PlaybackError::TestValue {
                        chan: *chan,
                        what: alloc::format!("{attr:?} = {value}"),
                    });
                }
                next.fixtures.insert(
                    *chan,
                    FixtureTest {
                        values: values.clone(),
                        raw: raw.clone(),
                    },
                );
            }
            PlaybackAction::ReleaseTest { chan: Some(chan) } => {
                next.fixtures.remove(chan);
            }
            PlaybackAction::ReleaseTest { chan: None } => next.fixtures.clear(),
            _ => {}
        }
        Ok(next)
    }

    /// Whether `action` is a test's, not a press on the desk.
    #[must_use]
    pub const fn tests(action: &PlaybackAction) -> bool {
        matches!(action, PlaybackAction::TestFixture { .. } | PlaybackAction::ReleaseTest { .. })
    }
}

/// A show made presses of a desk (#1149): the engine's, as it reads every
/// lighting item, `desk_convert.*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum DeskConvert {
    /// Every lighting item's scene, look and effect clips made presses of a
    /// desk made for them (a look column per lane's target, an FX column per
    /// effect's target), with the FX palettes its entries name, as one undo
    /// step; the show plays as it did. Refused while the show has a desk.
    ConvertShow,
    /// A starting desk from the rig: for each group, its level, colour,
    /// position, beam, FX and hit columns as its fixtures can use them,
    /// filled from the show's palettes and its library's effects (Full,
    /// Half and an FX palette per effect made when the show has none), as
    /// one undo step. Refused while the show has a desk.
    DeskFromRig,
    /// The desk given what a starting desk made now has and it doesn't (a
    /// scheme's slots added since, their hits; a new group's columns), as
    /// one undo step; nothing of its own changed or removed, an entry made
    /// by hand kept. On a show with no desk, [`DeskConvert::DeskFromRig`].
    RefreshDesk,
}

/// What anyone can read of the desk live: `playback_read.*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PlaybackRead {
    /// Every column's state ([`Live`]).
    DeskState,
    /// Every fixture under test ([`Tests`]).
    FixtureTests,
}

/// How much of the song's own lighting plays under a busk (the Console's
/// "Song cues", `docs/ignition/layers.md`). The busk's columns hold their
/// owner's choice by the override rule; this says whether the song's next
/// press of a column takes it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SongCues {
    /// The song's presses take back what the busk holds, column by column,
    /// at their next press (the override rule); its hits play.
    #[default]
    All,
    /// The busk keeps every column it holds but the hit tier's: the song's
    /// hits still flash over it, nothing else of the song comes back.
    Hits,
    /// The busk keeps every column it holds, hits too, until handed back.
    Off,
}

impl Live {
    /// The locks that make what the busk holds on `desk` follow `cues`:
    /// each column a hand or the auto mode has something live on, locked
    /// (the song's next press doesn't take it back) or let be, where it
    /// isn't so already. Columns the song owns are left alone.
    #[must_use]
    pub fn locks_for(&self, desk: &Desk, cues: SongCues) -> Vec<PlaybackAction> {
        self.columns
            .iter()
            .filter(|(_, state)| state.owner != Owner::Timeline && !state.live.is_empty())
            .filter_map(|(id, state)| {
                let column = desk.column(*id)?;
                let want = match cues {
                    SongCues::All => false,
                    SongCues::Hits => column.tier != Tier::Hit,
                    SongCues::Off => true,
                };
                (state.locked != want).then_some(PlaybackAction::LockColumn { column: *id, on: want })
            })
            .collect()
    }
}

impl Live {
    /// What `action`, pressed by `by` at `at` seconds of the timeline (the
    /// playhead), makes of this state on `desk`, or why it's refused. A
    /// press that takes the column takes it from `at`.
    ///
    /// # Errors
    /// [`PlaybackError`]: an unknown column or entry, a flash selected or a
    /// latch flashed, the automation on a pin column, a parameter out of
    /// its range.
    pub fn apply(&self, desk: &Desk, action: &PlaybackAction, by: &Owner, at: f64) -> Result<Live, PlaybackError> {
        let mut next = self.clone();
        let column = |id: ColumnId| desk.column(id).ok_or(PlaybackError::UnknownColumn { column: id.0 });
        let entry = |column: &Column, id: EntryId| {
            column.entry(id).cloned().ok_or(PlaybackError::UnknownEntry {
                column: column.id.0,
                entry: id.0,
            })
        };
        let pinned = |column: &Column| *by == Owner::Auto && column.tier == Tier::Pin;
        let since = (*by != Owner::Timeline).then_some(at);
        match action {
            PlaybackAction::SelectEntry { column: id, entry: which } => {
                let column = column(*id)?;
                let chosen = entry(column, *which)?;
                if chosen.mode == Mode::Flash {
                    return Err(PlaybackError::FlashSelected {
                        column: id.0,
                        entry: which.0,
                    });
                }
                if pinned(column) {
                    return Err(PlaybackError::PinnedColumn { column: id.0 });
                }
                if chosen.releases_all {
                    next.release_all(desk);
                    next.release_hits(desk, since);
                }
                let left = self.columns.get(id).map(|state| state.left(since)).unwrap_or_default();
                let state = next.columns.entry(*id).or_default();
                match column.exclusive {
                    Exclusive::One => state.live = alloc::vec![*which],
                    Exclusive::Any if !state.live.contains(which) => state.live.push(*which),
                    Exclusive::Any => {}
                }
                state.owner = by.clone();
                state.since = since;
                (state.leaving, state.arrived) = (left, false);
            }
            PlaybackAction::ReleaseColumn { column: id } => {
                let column = column(*id)?;
                if pinned(column) {
                    return Err(PlaybackError::PinnedColumn { column: id.0 });
                }
                let state = next.columns.entry(*id).or_default();
                state.live.clear();
                state.locked = false;
                state.owner = by.clone();
                state.since = since;
                (state.leaving, state.arrived) = (Vec::new(), false);
            }
            PlaybackAction::FlashEntry {
                column: id,
                entry: which,
                down,
            } => {
                let column = column(*id)?;
                entry(column, *which)?;
                // A flash never changes who owns the column: a latching
                // entry flashed (a busk one-shot's) plays over the show
                // while it's down, and takes nothing from it.
                let state = next.columns.entry(*id).or_default();
                state.held.retain(|e| e != which);
                state.goes_down(&Flashed::Entry(*which), since.filter(|_| *down));
                if *down {
                    state.held.push(*which);
                } else if state.held.is_empty() && state.effects.is_empty() {
                    state.flashed = None;
                    state.downs.clear();
                }
            }
            PlaybackAction::FlashEffect { column: id, effect, down } => {
                column(*id)?;
                if effect.trim().is_empty() {
                    return Err(PlaybackError::NoName);
                }
                let state = next.columns.entry(*id).or_default();
                let was_down = state.effects.iter().any(|e| e == effect);
                state.effects.retain(|e| e != effect);
                state.released.retain(|(e, ..)| e != effect);
                state.goes_down(&Flashed::Effect(effect.clone()), since.filter(|_| *down));
                if *down {
                    state.effects.push(effect.clone());
                } else {
                    if let (true, Some(at)) = (was_down, since) {
                        state.released.push((effect.clone(), at, state.params.level));
                    }
                    if state.held.is_empty() && state.effects.is_empty() {
                        state.flashed = None;
                        state.downs.clear();
                    }
                }
            }
            PlaybackAction::SetColumnParam { column: id, param, value } => {
                let column = column(*id)?;
                if !param.holds(*value) {
                    return Err(PlaybackError::ParamOutOfRange {
                        param: *param,
                        value: *value,
                    });
                }
                if pinned(column) {
                    return Err(PlaybackError::PinnedColumn { column: id.0 });
                }
                // A parameter moves how the column plays, not who plays it:
                // a busk's strength on a column the show plays leaves it the
                // show's.
                let state = next.columns.entry(*id).or_default();
                // In already: a fade set now is the next one's.
                if !state.live.is_empty() && state.since.is_some_and(|since| at > since) && state.is_in(at) {
                    state.arrived = true;
                }
                state.params.set(*param, *value);
            }
            PlaybackAction::LockColumn { column: id, on } => {
                column(*id)?;
                next.columns.entry(*id).or_default().locked = *on;
            }
            // Everything let go, a hold over the show too (back to the song).
            PlaybackAction::ReleaseAll => {
                next.release_all(desk);
                next.release_hits(desk, since);
                next.over_show = false;
            }
            PlaybackAction::HoldOverShow { on } => next.over_show = *on,
            PlaybackAction::SetManual { on } => next.manual = *on,
            PlaybackAction::RecallLook {
                look,
                energy,
                focus,
                fade,
                keep,
            } => {
                let saved = desk.look(*look).ok_or(PlaybackError::UnknownLook { look: look.0 })?;
                if let Some(value) = [*energy, *focus].into_iter().find(|v| !v.is_finite()) {
                    return Err(PlaybackError::ParamOutOfRange {
                        param: Param::Level,
                        value,
                    });
                }
                let steps = desk.look_steps(saved);
                let columns = saved
                    .state(&steps, *energy, *focus, desk)
                    .ok_or(PlaybackError::LookEmpty { look: look.0 })?;
                let cell = &LookCell {
                    energy: 0,
                    focus: Focus::All,
                    columns,
                };
                if let Some(fade) = fade
                    && !Param::Fade.holds(*fade)
                {
                    return Err(PlaybackError::ParamOutOfRange {
                        param: Param::Fade,
                        value: *fade,
                    });
                }
                next.recall(desk, cell, by, since, keep);
                if let Some(fade) = fade {
                    for each in &cell.columns {
                        if let Some(state) = next.columns.get_mut(&each.column) {
                            state.params.fade = *fade;
                        }
                    }
                }
            }
            PlaybackAction::SetMasters {
                intensity,
                fx_size,
                fx_speed,
            } => {
                let mut masters = next.masters;
                masters.intensity = intensity.unwrap_or(masters.intensity);
                masters.fx_size = fx_size.unwrap_or(masters.fx_size);
                masters.fx_speed = fx_speed.unwrap_or(masters.fx_speed);
                if !masters.holds() || ![masters.intensity, masters.fx_size, masters.fx_speed].iter().all(|v| v.is_finite()) {
                    let value = [(*intensity, 0.0, 1.0), (*fx_size, 0.0, 1.0), (*fx_speed, 0.25, 4.0)]
                        .into_iter()
                        .find_map(|(v, lo, hi)| v.filter(|v| !(lo..=hi).contains(v)))
                        .unwrap_or(f32::NAN);
                    return Err(PlaybackError::ParamOutOfRange {
                        param: Param::Level,
                        value,
                    });
                }
                next.masters = masters;
            }
            // A test isn't a press on the desk: `Tests::apply` holds it.
            // Nor is a freeze: the engine holds it over the outlet.
            PlaybackAction::TestFixture { .. } | PlaybackAction::ReleaseTest { .. } | PlaybackAction::Freeze { .. } => {}
        }
        // Nothing fades out under what cuts in.
        for state in next.columns.values_mut().filter(|state| state.params.fade <= 0.0) {
            state.leaving.clear();
        }
        next.columns.retain(|_, state| *state != ColumnState::default());
        Ok(next)
    }

    /// Every column but the protected: nothing live, no hold, back to the
    /// timeline.
    fn release_all(&mut self, desk: &Desk) {
        self.release_all_but(desk, &[]);
    }

    /// Every library hit held on a column that isn't protected, let go at
    /// `at`.
    fn release_hits(&mut self, desk: &Desk, at: Option<f64>) {
        for column in desk.columns.iter().filter(|c| !c.protected) {
            let Some(state) = self.columns.get_mut(&column.id) else { continue };
            for effect in core::mem::take(&mut state.effects) {
                state.released.retain(|(e, ..)| *e != effect);
                state.released.extend(at.map(|at| (effect, at, state.params.level)));
            }
            state.flashed = None;
            state.downs.clear();
        }
    }

    /// Every column but the protected and `keep` released.
    fn release_all_but(&mut self, desk: &Desk, keep: &[ColumnId]) {
        for column in desk.columns.iter().filter(|c| !c.protected && !keep.contains(&c.id)) {
            if let Some(state) = self.columns.get_mut(&column.id) {
                state.live.clear();
                state.held.clear();
                state.locked = false;
                state.owner = Owner::Timeline;
                state.since = None;
                (state.leaving, state.arrived) = (Vec::new(), false);
            }
        }
    }
}

fn full() -> f32 {
    1.0
}

/// The JSON Schemas of [`DeskAction`], [`PlaybackAction`] and [`PlaybackRead`].
pub fn desk_schema() -> schemars::Schema {
    schemars::schema_for!(DeskAction)
}

pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(PlaybackAction)
}

pub fn read_schema() -> schemars::Schema {
    schemars::schema_for!(PlaybackRead)
}
