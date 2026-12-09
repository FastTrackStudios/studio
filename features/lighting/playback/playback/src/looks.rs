//! **Dynamic looks** (the owner's): a saved look isn't one state but a
//! grid of them over two things a person moves live, the ENERGY (how hard
//! the lights go, Chill to Crazy: the desk's [`Desk::energy_levels`], a
//! list so more can be added) and the FOCUS (the whole band, or the lead
//! vocalists: mainly how the front washes sit). Each [`LookCell`] is a
//! whole desk state: the entries live in each column and their
//! parameters, FX included.
//!
//! Programmed by recording: set the stage with the desk, pick a cell, and
//! [`DeskAction::RecordLookCell`] stores what's live there
//! ([`Live::record`]). Played by [`PlaybackAction::RecallLook`]: every
//! column but the protected released, the cell's entries selected with its
//! parameters. A cell not recorded plays the nearest recorded energy at the
//! same focus, then at the other ([`Look::cell`]).
//!
//! **Live FX by meaning** ([`FxKind`]): a HIT (a one-time blast, pressed
//! and held), a BUILD (grows to full on a fader, or over a length set
//! before it fires) and a FILL (held through a big moment). Each kind has
//! the desk's global palette ([`Desk::live_fx`], [`DeskAction::SetLiveFx`]);
//! a look adds its own or takes out what doesn't suit it
//! ([`Look::include`], [`Look::exclude`], [`DeskAction::SetLookFx`]):
//! [`Desk::effective_fx`]. An item is a desk entry by name (on every group
//! that has it) or a library effect by name, never an effect of the desk's
//! own making.
//!
//! A look names columns and entries by number; one whose column or entry
//! has since gone plays without it (never refused on reading: a desk with
//! looks reads as it was saved).

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Column, ColumnId, Desk, DeskAction, EntryId, Live, Mode, Params, PlaybackError};

/// A saved look, by number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct LookId(pub u32);

/// Who the light is on: the whole band, or the lead vocalists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Focus {
    #[default]
    Band,
    Lead,
}

impl Focus {
    pub const ALL: [Focus; 2] = [Focus::Band, Focus::Lead];

    #[must_use]
    pub fn other(self) -> Focus {
        match self {
            Focus::Band => Focus::Lead,
            Focus::Lead => Focus::Band,
        }
    }
}

/// The energy levels a desk has until it names its own, calmest first.
pub const ENERGIES: [&str; 4] = ["Chill", "Standard", "Energetic", "Crazy"];

/// One column of a cell: its entries live, in the order selected, and
/// their parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CellColumn {
    pub column: ColumnId,
    #[serde(default)]
    pub live: Vec<EntryId>,
    #[serde(default)]
    pub params: Params,
}

/// One version of a look: an energy (its place among the desk's levels)
/// at a focus, and the desk state it plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LookCell {
    pub energy: u8,
    #[serde(default)]
    pub focus: Focus,
    #[serde(default)]
    pub columns: Vec<CellColumn>,
}

/// What a live FX means, its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FxKind {
    /// A one-time blast while pressed.
    Hit,
    /// Grows to full: by a fader, or over a length set before it fires.
    Build,
    /// Held through a big moment (a drum fill): crazy strobes, chases.
    Fill,
}

impl FxKind {
    pub const ALL: [FxKind; 3] = [FxKind::Hit, FxKind::Build, FxKind::Fill];
}

/// One item of a live FX palette.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum FxItem {
    /// The desk's entries of this name, on every group that has one.
    Entry { name: String },
    /// The library effect of this name.
    Effect { effect: String },
}

/// One kind's global palette.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LiveFx {
    pub kind: FxKind,
    #[serde(default)]
    pub items: Vec<FxItem>,
}

/// A look's change to one kind's palette.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FxOverride {
    pub kind: FxKind,
    /// Added for this look.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub include: Vec<FxItem>,
    /// Taken out for this look.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<FxItem>,
}

/// What STOP does while held: the stage dark, or held as it is. Either
/// way it all comes back exactly on letting go
/// ([`PlaybackAction::Freeze`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StopMode {
    #[default]
    Blackout,
    Freeze,
}

/// A colour theme: an ordered set of colour palettes (by name) the
/// scheme's slots take in turn, so looks that name a slot (primary,
/// secondary, accent) recolour with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Theme {
    pub name: String,
    #[serde(default)]
    pub colours: Vec<String>,
}

/// A saved look: its name, the cells recorded, its changes to the live FX
/// palettes, its own STOP.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Look {
    pub id: LookId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<LookCell>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fx: Vec<FxOverride>,
    /// Its STOP; none: the desk's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<StopMode>,
}

impl Look {
    /// A look of this name with nothing recorded.
    #[must_use]
    pub fn new(id: LookId, name: impl Into<String>) -> Look {
        Look { id, name: name.into(), cells: Vec::new(), fx: Vec::new(), stop: None }
    }

    /// The cell recorded at exactly `energy` and `focus`.
    #[must_use]
    pub fn recorded(&self, energy: u8, focus: Focus) -> Option<&LookCell> {
        self.cells.iter().find(|cell| cell.energy == energy && cell.focus == focus)
    }

    /// The cell that plays at `energy` and `focus`: that one when it's
    /// recorded, else the nearest recorded energy at the same focus (the
    /// calmer of two as near), else the same at the other focus.
    #[must_use]
    pub fn cell(&self, energy: u8, focus: Focus) -> Option<&LookCell> {
        let nearest = |focus: Focus| self.cells.iter().filter(|cell| cell.focus == focus).min_by_key(|cell| (cell.energy.abs_diff(energy), cell.energy));
        nearest(focus).or_else(|| nearest(focus.other()))
    }
}

impl Desk {
    /// Its energy levels, calmest first: its own, else [`ENERGIES`].
    #[must_use]
    pub fn energy_levels(&self) -> Vec<String> {
        if self.energies.is_empty() { ENERGIES.iter().map(|name| String::from(*name)).collect() } else { self.energies.clone() }
    }

    /// What STOP does while `look` plays: its own, else the desk's.
    #[must_use]
    pub fn stop_mode(&self, look: Option<LookId>) -> StopMode {
        look.and_then(|id| self.look(id)).and_then(|look| look.stop).unwrap_or(self.stop)
    }

    /// The global palette of `kind`.
    #[must_use]
    pub fn fx_palette(&self, kind: FxKind) -> &[FxItem] {
        self.live_fx.iter().find(|each| each.kind == kind).map_or(&[], |each| each.items.as_slice())
    }

    /// The palette of `kind` while `look` plays: the global one, less what
    /// the look takes out, then what it adds (each once, in order).
    #[must_use]
    pub fn effective_fx(&self, look: Option<LookId>, kind: FxKind) -> Vec<FxItem> {
        let over = look.and_then(|id| self.look(id)).and_then(|look| look.fx.iter().find(|each| each.kind == kind));
        let mut out: Vec<FxItem> = self.fx_palette(kind).iter().filter(|item| over.is_none_or(|o| !o.exclude.contains(item))).cloned().collect();
        for item in over.map_or(&[][..], |o| o.include.as_slice()) {
            if !out.contains(item) {
                out.push(item.clone());
            }
        }
        out
    }

    #[must_use]
    pub fn look(&self, id: LookId) -> Option<&Look> {
        self.looks.iter().find(|look| look.id == id)
    }

    /// The look of this name.
    #[must_use]
    pub fn look_named(&self, name: &str) -> Option<&Look> {
        self.looks.iter().find(|look| look.name == name)
    }

    fn look_at(&self, id: LookId) -> Result<usize, PlaybackError> {
        self.looks.iter().position(|look| look.id == id).ok_or(PlaybackError::UnknownLook { look: id.0 })
    }

    fn check_look_name(&self, name: &str, id: LookId) -> Result<(), PlaybackError> {
        if name.trim().is_empty() {
            return Err(PlaybackError::NoName);
        }
        if self.looks.iter().any(|look| look.id != id && look.name == name) {
            return Err(PlaybackError::DuplicateLook { name: name.into() });
        }
        Ok(())
    }

    /// A cell's columns and entries are this desk's, latched.
    fn check_cell(&self, cell: &LookCell) -> Result<(), PlaybackError> {
        let levels = self.energy_levels().len();
        if usize::from(cell.energy) >= levels {
            return Err(PlaybackError::EnergyOutOfRange { energy: cell.energy, levels: levels as u32 });
        }
        for each in &cell.columns {
            let column = self.column(each.column).ok_or(PlaybackError::UnknownColumn { column: each.column.0 })?;
            for id in &each.live {
                let entry = column.entry(*id).ok_or(PlaybackError::UnknownEntry { column: column.id.0, entry: id.0 })?;
                if entry.mode == Mode::Flash {
                    return Err(PlaybackError::FlashSelected { column: column.id.0, entry: id.0 });
                }
            }
        }
        Ok(())
    }

    /// The looks part of [`Desk::apply`]: `next` is this desk's copy.
    pub(crate) fn apply_look(&self, next: &mut Desk, action: &DeskAction) -> Result<(), PlaybackError> {
        match action {
            DeskAction::AddLook { look, index } => {
                if self.look(look.id).is_some() {
                    return Err(PlaybackError::LookTaken { look: look.id.0 });
                }
                self.check_look_name(&look.name, look.id)?;
                next.looks.insert((*index).min(next.looks.len()), look.clone());
            }
            DeskAction::RenameLook { look, name } => {
                let at = self.look_at(*look)?;
                self.check_look_name(name, *look)?;
                next.looks[at].name = name.clone();
            }
            DeskAction::RemoveLook { look } => {
                let at = self.look_at(*look)?;
                next.looks.remove(at);
            }
            DeskAction::RecordLookCell { look, cell } => {
                let at = self.look_at(*look)?;
                self.check_cell(cell)?;
                let cells = &mut next.looks[at].cells;
                cells.retain(|each| (each.energy, each.focus) != (cell.energy, cell.focus));
                cells.push(cell.clone());
                cells.sort_by_key(|each| (each.focus, each.energy));
            }
            DeskAction::ClearLookCell { look, energy, focus } => {
                let at = self.look_at(*look)?;
                next.looks[at].cells.retain(|each| (each.energy, each.focus) != (*energy, *focus));
            }
            DeskAction::SetLiveFx { kind, items } => {
                next.live_fx.retain(|each| each.kind != *kind);
                if !items.is_empty() {
                    next.live_fx.push(LiveFx { kind: *kind, items: items.clone() });
                    next.live_fx.sort_by_key(|each| each.kind);
                }
            }
            DeskAction::SetLookFx { look, kind, include, exclude } => {
                let at = self.look_at(*look)?;
                let fx = &mut next.looks[at].fx;
                fx.retain(|each| each.kind != *kind);
                if !include.is_empty() || !exclude.is_empty() {
                    fx.push(FxOverride { kind: *kind, include: include.clone(), exclude: exclude.clone() });
                    fx.sort_by_key(|each| each.kind);
                }
            }
            DeskAction::SetStop { look: None, mode } => next.stop = mode.unwrap_or_default(),
            DeskAction::SetStop { look: Some(look), mode } => {
                let at = self.look_at(*look)?;
                next.looks[at].stop = *mode;
            }
            DeskAction::SetThemes { themes } => {
                if themes.iter().any(|theme| theme.name.trim().is_empty()) {
                    return Err(PlaybackError::NoName);
                }
                next.themes = themes.clone();
            }
            DeskAction::SetEnergies { names } => {
                if names.iter().any(|name| name.trim().is_empty()) {
                    return Err(PlaybackError::NoName);
                }
                next.energies = if names.iter().map(String::as_str).eq(ENERGIES) { Vec::new() } else { names.clone() };
            }
            _ => {}
        }
        Ok(())
    }

    /// The look actions that take this desk's looks and levels to `to`'s:
    /// looks alike from the first stay, the rest go and `to`'s come whole.
    pub(crate) fn look_actions_to(&self, to: &Desk) -> Vec<DeskAction> {
        let mut out = Vec::new();
        if self.energies != to.energies {
            out.push(DeskAction::SetEnergies { names: to.energies.clone() });
        }
        if self.stop != to.stop {
            out.push(DeskAction::SetStop { look: None, mode: Some(to.stop) });
        }
        if self.themes != to.themes {
            out.push(DeskAction::SetThemes { themes: to.themes.clone() });
        }
        for kind in FxKind::ALL {
            if self.fx_palette(kind) != to.fx_palette(kind) {
                out.push(DeskAction::SetLiveFx { kind, items: to.fx_palette(kind).to_vec() });
            }
        }
        let keep = self.looks.iter().zip(&to.looks).take_while(|(a, b)| a == b).count();
        out.extend(self.looks[keep..].iter().map(|look| DeskAction::RemoveLook { look: look.id }));
        out.extend(to.looks[keep..].iter().enumerate().map(|(n, look)| DeskAction::AddLook { look: look.clone(), index: keep + n }));
        out
    }
}

impl Live {
    /// What's live now as a look's cell holds it: every column with an
    /// entry selected, in the desk's order, with its parameters.
    #[must_use]
    pub fn record(&self, desk: &Desk) -> Vec<CellColumn> {
        desk.columns
            .iter()
            .filter_map(|column| {
                let state = self.columns.get(&column.id)?;
                (!state.live.is_empty()).then(|| CellColumn { column: column.id, live: state.live.clone(), params: state.params })
            })
            .collect()
    }

    /// The look part of [`Live::apply`]: `cell` played on `desk` (every
    /// column but the protected released first), each column it names
    /// taken by `by` from `since`; a column or entry gone since it was
    /// recorded, or a pin column the automation can't take, left out.
    pub(crate) fn recall(&mut self, desk: &Desk, cell: &LookCell, by: &crate::Owner, since: Option<f64>) {
        self.release_all(desk);
        for each in &cell.columns {
            let Some(column) = desk.column(each.column) else { continue };
            if *by == crate::Owner::Auto && column.tier == crate::Tier::Pin {
                continue;
            }
            let mut live: Vec<EntryId> = each.live.iter().copied().filter(|id| latched(column, *id)).collect();
            if column.exclusive == crate::Exclusive::One && live.len() > 1 {
                live.drain(..live.len() - 1);
            }
            if live.is_empty() {
                continue;
            }
            let state = self.columns.entry(column.id).or_default();
            state.live = live;
            state.params = each.params;
            state.owner = by.clone();
            state.since = since;
        }
    }
}

fn latched(column: &Column, id: EntryId) -> bool {
    column.entry(id).is_some_and(|entry| entry.mode == Mode::Latch)
}
