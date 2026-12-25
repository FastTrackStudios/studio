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
//! **Live FX by meaning, by tags** ([`FxKind`]): HIT, BUILD, FILL, STOP,
//! the ending's SWELL and FINAL hits. Every desk entry and library effect
//! carries tags ([`crate::Entry::tags`], [`Desk::effect_tags`]); each kind's
//! palette is a selection of tags: the desk's ([`DeskAction::SetLiveFx`]; a
//! kind with none selects its own name, `hit`, `build`…), with a look's own
//! tags added and some taken out ([`DeskAction::SetLookFx`]):
//! [`Desk::fx_tags`]. What plays is picked from whatever carries them,
//! never an effect of the desk's own making.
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

/// How much of the band the front light shows, in order: a fader's five
/// marks, evenly ([`Focus::at`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Focus {
    /// No front light on the band.
    Dark,
    /// Back and side light only, faces dark.
    Silhouette,
    /// A low general front wash.
    Ambient,
    /// The lead position(s) lit, the rest at ambient or lower.
    Lead,
    /// The whole band lit (what a look was recorded at before focus had
    /// five steps: `band`).
    #[default]
    #[serde(alias = "band")]
    All,
}

impl Focus {
    pub const ALL: [Focus; 5] = [Focus::Dark, Focus::Silhouette, Focus::Ambient, Focus::Lead, Focus::All];

    /// Its place on the focus fader, 0 to 1.
    #[must_use]
    pub fn at(self) -> f32 {
        Focus::ALL.iter().position(|f| *f == self).unwrap_or(4) as f32 / 4.0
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

/// One version of a look: at one of its energy steps (the step's number,
/// [`crate::EnergyStep::id`]) and a focus, the desk state it plays.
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
    /// The band's stop: a one-time stop, then low until let go.
    Stop,
    /// The ending's hits: bigger, more final.
    Final,
    /// The ending held: the stage swells.
    Swell,
}

impl FxKind {
    pub const ALL: [FxKind; 6] = [FxKind::Hit, FxKind::Build, FxKind::Fill, FxKind::Stop, FxKind::Final, FxKind::Swell];

    /// Its own name as a tag: what its palette selects until the desk says.
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            FxKind::Hit => "hit",
            FxKind::Build => "build",
            FxKind::Fill => "fill",
            FxKind::Stop => "stop",
            FxKind::Final => "final",
            FxKind::Swell => "swell",
        }
    }
}

/// One kind's global palette: the tags it selects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LiveFx {
    pub kind: FxKind,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// A look's change to one kind's palette.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FxOverride {
    pub kind: FxKind,
    /// Tags selected too, for this look.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub include: Vec<String>,
    /// What carries one of these is left out, for this look.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
}

/// A palette as tags: what carries one of `any` and none of `not`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FxTags {
    pub any: Vec<String>,
    pub not: Vec<String>,
}

impl FxTags {
    /// Whether something carrying `tags` is in it.
    #[must_use]
    pub fn selects(&self, tags: &[String]) -> bool {
        tags.iter().any(|tag| self.any.contains(tag)) && !tags.iter().any(|tag| self.not.contains(tag))
    }
}

/// A library effect's tags, kept with the show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EffectTags {
    pub effect: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// A colour preset: an ordered set of colour palettes (by name) the
/// scheme's slots take in turn, so looks that name a slot (primary,
/// secondary, accent) recolour with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ColourPreset {
    pub name: String,
    #[serde(default)]
    pub colours: Vec<String>,
}

/// A saved look: its name, the cells recorded, its changes to the live FX
/// palettes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Look {
    pub id: LookId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<LookCell>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fx: Vec<FxOverride>,
    /// Its energy steps along the fader; none: the desk's levels, evenly
    /// ([`Desk::look_steps`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<crate::EnergyStep>,
}

impl Look {
    /// A look of this name with nothing recorded.
    #[must_use]
    pub fn new(id: LookId, name: impl Into<String>) -> Look {
        Look {
            id,
            name: name.into(),
            cells: Vec::new(),
            fx: Vec::new(),
            steps: Vec::new(),
        }
    }

    /// The cell recorded at exactly `energy` and `focus`.
    #[must_use]
    pub fn recorded(&self, energy: u8, focus: Focus) -> Option<&LookCell> {
        self.cells.iter().find(|cell| cell.energy == energy && cell.focus == focus)
    }
}

impl Desk {
    /// Its energy levels, calmest first: its own, else [`ENERGIES`].
    #[must_use]
    pub fn energy_levels(&self) -> Vec<String> {
        if self.energies.is_empty() {
            ENERGIES.iter().map(|name| String::from(*name)).collect()
        } else {
            self.energies.clone()
        }
    }

    /// The tags the desk's palette of `kind` selects: its own, else the
    /// kind's name.
    #[must_use]
    pub fn fx_palette(&self, kind: FxKind) -> Vec<String> {
        self.live_fx
            .iter()
            .find(|each| each.kind == kind)
            .map_or_else(|| alloc::vec![String::from(kind.tag())], |each| each.tags.clone())
    }

    /// The palette of `kind` while `look` plays, as tags: the desk's, with
    /// the look's own added, less what carries a tag the look leaves out.
    #[must_use]
    pub fn fx_tags(&self, look: Option<LookId>, kind: FxKind) -> FxTags {
        let over = look
            .and_then(|id| self.look(id))
            .and_then(|look| look.fx.iter().find(|each| each.kind == kind));
        let mut any = self.fx_palette(kind);
        for tag in over.map_or(&[][..], |o| o.include.as_slice()) {
            if !any.contains(tag) {
                any.push(tag.clone());
            }
        }
        FxTags {
            any,
            not: over.map(|o| o.exclude.clone()).unwrap_or_default(),
        }
    }

    /// A library effect's tags, as the show keeps them.
    #[must_use]
    pub fn tags_of_effect(&self, effect: &str) -> &[String] {
        self.effect_tags
            .iter()
            .find(|each| each.effect == effect)
            .map_or(&[], |each| each.tags.as_slice())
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
        self.looks
            .iter()
            .position(|look| look.id == id)
            .ok_or(PlaybackError::UnknownLook { look: id.0 })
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

    /// A cell is at one of `look`'s steps; its columns and entries are this
    /// desk's, latched.
    fn check_cell(&self, look: &Look, cell: &LookCell) -> Result<(), PlaybackError> {
        let steps = self.look_steps(look);
        if !steps.iter().any(|step| step.id == cell.energy) {
            return Err(PlaybackError::EnergyOutOfRange {
                energy: cell.energy,
                levels: steps.len() as u32,
            });
        }
        for each in &cell.columns {
            let column = self
                .column(each.column)
                .ok_or(PlaybackError::UnknownColumn { column: each.column.0 })?;
            for id in &each.live {
                let entry = column.entry(*id).ok_or(PlaybackError::UnknownEntry {
                    column: column.id.0,
                    entry: id.0,
                })?;
                if entry.mode == Mode::Flash {
                    return Err(PlaybackError::FlashSelected {
                        column: column.id.0,
                        entry: id.0,
                    });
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
                self.check_cell(&self.looks[at], cell)?;
                let cells = &mut next.looks[at].cells;
                cells.retain(|each| (each.energy, each.focus) != (cell.energy, cell.focus));
                cells.push(cell.clone());
                cells.sort_by_key(|each| (each.focus, each.energy));
            }
            DeskAction::ClearLookCell { look, energy, focus } => {
                let at = self.look_at(*look)?;
                next.looks[at].cells.retain(|each| (each.energy, each.focus) != (*energy, *focus));
            }
            DeskAction::SetLiveFx { kind, tags } => {
                next.live_fx.retain(|each| each.kind != *kind);
                if tags.as_slice() != [String::from(kind.tag())] {
                    next.live_fx.push(LiveFx {
                        kind: *kind,
                        tags: tags.clone(),
                    });
                    next.live_fx.sort_by_key(|each| each.kind);
                }
            }
            DeskAction::SetEffectTags { effect, tags } => {
                if effect.trim().is_empty() {
                    return Err(PlaybackError::NoName);
                }
                next.effect_tags.retain(|each| each.effect != *effect);
                if !tags.is_empty() {
                    next.effect_tags.push(EffectTags {
                        effect: effect.clone(),
                        tags: tags.clone(),
                    });
                    next.effect_tags.sort_by(|a, b| a.effect.cmp(&b.effect));
                }
            }
            DeskAction::SetLookFx {
                look,
                kind,
                include,
                exclude,
            } => {
                let at = self.look_at(*look)?;
                let fx = &mut next.looks[at].fx;
                fx.retain(|each| each.kind != *kind);
                if !include.is_empty() || !exclude.is_empty() {
                    fx.push(FxOverride {
                        kind: *kind,
                        include: include.clone(),
                        exclude: exclude.clone(),
                    });
                    fx.sort_by_key(|each| each.kind);
                }
            }
            DeskAction::SetLookSteps { look, steps } => {
                let at = self.look_at(*look)?;
                if steps.iter().any(|step| step.name.trim().is_empty()) {
                    return Err(PlaybackError::NoName);
                }
                if let Some(step) = steps.iter().find(|step| !(0.0..=1.0).contains(&step.at)) {
                    return Err(PlaybackError::ParamOutOfRange {
                        param: crate::Param::Level,
                        value: step.at,
                    });
                }
                if let Some((n, step)) = steps
                    .iter()
                    .enumerate()
                    .find(|(n, step)| steps[..*n].iter().any(|other| other.id == step.id))
                {
                    return Err(PlaybackError::EnergyOutOfRange {
                        energy: step.id,
                        levels: n as u32,
                    });
                }
                let edited = &mut next.looks[at];
                edited.steps = steps.clone();
                let kept: Vec<u8> = self.look_steps(edited).iter().map(|step| step.id).collect();
                edited.cells.retain(|cell| kept.contains(&cell.energy));
            }
            DeskAction::SetColourPresets { presets } => {
                if presets.iter().any(|preset| preset.name.trim().is_empty()) {
                    return Err(PlaybackError::NoName);
                }
                next.presets = presets.clone();
            }
            DeskAction::SetEnergies { names } => {
                if names.iter().any(|name| name.trim().is_empty()) {
                    return Err(PlaybackError::NoName);
                }
                next.energies = if names.iter().map(String::as_str).eq(ENERGIES) {
                    Vec::new()
                } else {
                    names.clone()
                };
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
            out.push(DeskAction::SetEnergies {
                names: to.energies.clone(),
            });
        }
        if self.presets != to.presets {
            out.push(DeskAction::SetColourPresets {
                presets: to.presets.clone(),
            });
        }
        if self.plan != to.plan {
            out.push(DeskAction::SetIgnitionPlan { plan: to.plan.clone() });
        }
        if self.cues != to.cues {
            out.push(DeskAction::SetIgnitionCues { cues: to.cues.clone() });
        }
        for kind in FxKind::ALL {
            if self.fx_palette(kind) != to.fx_palette(kind) {
                out.push(DeskAction::SetLiveFx {
                    kind,
                    tags: to.fx_palette(kind),
                });
            }
        }
        let gone = self
            .effect_tags
            .iter()
            .filter(|each| !to.effect_tags.iter().any(|t| t.effect == each.effect));
        out.extend(gone.map(|each| DeskAction::SetEffectTags {
            effect: each.effect.clone(),
            tags: Vec::new(),
        }));
        out.extend(
            to.effect_tags
                .iter()
                .filter(|each| !self.effect_tags.contains(each))
                .map(|each| DeskAction::SetEffectTags {
                    effect: each.effect.clone(),
                    tags: each.tags.clone(),
                }),
        );
        let keep = self.looks.iter().zip(&to.looks).take_while(|(a, b)| a == b).count();
        out.extend(self.looks[keep..].iter().map(|look| DeskAction::RemoveLook { look: look.id }));
        out.extend(to.looks[keep..].iter().enumerate().map(|(n, look)| DeskAction::AddLook {
            look: look.clone(),
            index: keep + n,
        }));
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
                (!state.live.is_empty()).then(|| CellColumn {
                    column: column.id,
                    live: state.live.clone(),
                    params: state.params,
                })
            })
            .collect()
    }

    /// The look part of [`Live::apply`]: `cell` played on `desk` (every
    /// column but the protected released first), each column it names
    /// taken by `by` from `since`; a column or entry gone since it was
    /// recorded, or a pin column the automation can't take, left out.
    pub(crate) fn recall(&mut self, desk: &Desk, cell: &LookCell, by: &crate::Owner, since: Option<f64>, keep: &[crate::ColumnId]) {
        // A hit held down is the hand's until it's let go, whatever look is
        // taken meanwhile.
        let held = self.columns.iter().filter(|(_, state)| !state.held.is_empty());
        let held: Vec<_> = held
            .map(|(id, state)| (*id, state.held.clone(), state.owner.clone(), state.since))
            .collect();
        let mut left: alloc::collections::BTreeMap<_, _> =
            self.columns.iter().filter_map(|(id, state)| Some((*id, state.left()?))).collect();
        self.release_all_but(desk, keep);
        for (column, held, owner, since) in held {
            let state = self.columns.entry(column).or_default();
            (state.held, state.owner, state.since) = (held, owner, since);
        }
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
            (state.leaving, state.arrived) = (left.remove(&column.id), false);
        }
    }
}

fn latched(column: &Column, id: EntryId) -> bool {
    column.entry(id).is_some_and(|entry| entry.mode == Mode::Latch)
}
