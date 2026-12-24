//! **Energy is a fader** (the owner's): 0 to 1, and each look has its own
//! steps along it ([`EnergyStep`]: a name and a place, any number; a look
//! with none has the desk's levels, evenly). A look's cells are recorded at
//! its steps; the fader between two recorded steps TWEENS them ([`tween`]),
//! by family:
//!
//! - **The same entry both sides** (a level, a colour, an effect): it plays,
//!   its parameters (level, rate, size, spread) between the two.
//! - **A column one side only:** an intensity or an effect fades with the
//!   fader (its level toward nothing at the side without it); anything
//!   else (a colour, a position, a beam) plays to the midpoint.
//! - **Different entries** (another colour, another effect, another gobo
//!   or position): they switch at the midpoint, each with its own
//!   parameters. A column plays one entry, and the desk's evaluator has no
//!   blend of two palettes yet, so a colour mix or a crossfade of two
//!   effects is a switch for now.
//!
//! A step not recorded is tweened over: the fader reads the recorded steps
//! either side. Past the last, that one.
//!
//! **Energy is also the intensity** (the owner's): below the look's FIRST
//! step the whole look fades, its intensities and effects scaled by
//! `energy / first.at` ([`intensity`]), to dark at 0. So a look never has a
//! black step of its own (Black Out, Blue Out, Walk-in are holds); a look
//! whose first step sits at 0 has no fade below it. FOCUS is a fader
//! too, over five steps ([`Focus`]): the same tween between the recorded
//! focus steps either side ([`Look::state`]).

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{CellColumn, Desk, Family, Focus, Look, LookCell, Params};

/// One energy step of a look: its number (what its cells are recorded at,
/// kept as it's renamed or moved), its name and its place on the fader, 0
/// to 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EnergyStep {
    pub id: u8,
    pub name: String,
    pub at: f32,
}

/// Where the fader is between two recorded cells: `t` of the way from
/// `lower` to `upper` (the same cell past either end).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span<'a> {
    pub lower: &'a LookCell,
    pub upper: &'a LookCell,
    pub t: f32,
}

/// Where a look's first step sits when nothing names its place: above 0,
/// so 0 is dark and nudging the fader up fades the look in.
pub const FIRST_STEP_AT: f32 = 0.2;

/// `names` evenly along the fader from [`FIRST_STEP_AT`] to 1, numbered in
/// order (one step sits at [`FIRST_STEP_AT`]). A look's saved steps keep
/// their places; this is only for a look that names none.
#[must_use]
pub fn evenly(names: &[String]) -> Vec<EnergyStep> {
    let last = names.len().saturating_sub(1).max(1) as f32;
    names
        .iter()
        .enumerate()
        .map(|(n, name)| EnergyStep {
            id: n as u8,
            name: name.clone(),
            at: FIRST_STEP_AT + (1.0 - FIRST_STEP_AT) * n as f32 / last,
        })
        .collect()
}

impl Desk {
    /// `look`'s steps along the fader, in order: its own, else the desk's
    /// levels evenly.
    #[must_use]
    pub fn look_steps(&self, look: &Look) -> Vec<EnergyStep> {
        let mut steps = if look.steps.is_empty() {
            evenly(&self.energy_levels())
        } else {
            look.steps.clone()
        };
        steps.sort_by(|a, b| a.at.total_cmp(&b.at));
        steps
    }
}

impl Look {
    /// The recorded cells either side of `energy` at exactly `focus`, on
    /// `steps`.
    #[must_use]
    pub fn span(&self, steps: &[EnergyStep], energy: f32, focus: Focus) -> Option<Span<'_>> {
        let mut at: Vec<(f32, &LookCell)> = steps
            .iter()
            .filter_map(|step| self.recorded(step.id, focus).map(|cell| (step.at, cell)))
            .collect();
        at.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (first, last) = (*at.first()?, *at.last()?);
        let energy = energy.clamp(0.0, 1.0);
        if energy <= first.0 {
            return Some(Span {
                lower: first.1,
                upper: first.1,
                t: 0.0,
            });
        }
        if energy >= last.0 {
            return Some(Span {
                lower: last.1,
                upper: last.1,
                t: 0.0,
            });
        }
        let upper = at.iter().position(|(place, _)| *place >= energy)?;
        let ((lo, lower), (hi, upper)) = (at[upper - 1], at[upper]);
        let t = if hi > lo { (energy - lo) / (hi - lo) } else { 0.0 };
        Some(Span { lower, upper, t })
    }

    /// What plays at `energy` and `focus` (each 0 to 1) on `desk`: at the
    /// recorded focus steps either side of `focus` (past the ends, the
    /// end), each tweened along the energy, then the two tweened by
    /// focus. None: nothing recorded.
    #[must_use]
    pub fn state(&self, steps: &[EnergyStep], energy: f32, focus: f32, desk: &Desk) -> Option<Vec<CellColumn>> {
        let mut columns = self.focused(steps, energy, focus, desk)?;
        let scale = intensity(steps, energy);
        if scale < 1.0 {
            for each in &mut columns {
                if desk
                    .column(each.column)
                    .is_some_and(|c| matches!(c.family, Family::Intensity | Family::Fx))
                {
                    each.params.level *= scale;
                }
            }
        }
        Some(columns)
    }

    /// [`Look::state`] before the fade below the first step.
    fn focused(&self, steps: &[EnergyStep], energy: f32, focus: f32, desk: &Desk) -> Option<Vec<CellColumn>> {
        let recorded: Vec<Focus> = Focus::ALL
            .into_iter()
            .filter(|each| self.cells.iter().any(|cell| cell.focus == *each))
            .collect();
        let (first, last) = (*recorded.first()?, *recorded.last()?);
        let focus = focus.clamp(0.0, 1.0);
        let at = |each: Focus| self.span(steps, energy, each).map(|span| tween(&span, desk));
        if focus <= first.at() {
            return at(first);
        }
        if focus >= last.at() {
            return at(last);
        }
        let upper = recorded.iter().position(|each| each.at() >= focus)?;
        let (lo, hi) = (recorded[upper - 1], recorded[upper]);
        let t = (focus - lo.at()) / (hi.at() - lo.at());
        let (a, b) = (
            LookCell {
                energy: 0,
                focus: lo,
                columns: at(lo)?,
            },
            LookCell {
                energy: 0,
                focus: hi,
                columns: at(hi)?,
            },
        );
        Some(tween(&Span { lower: &a, upper: &b, t }, desk))
    }
}

/// How much of a look plays at `energy` on its `steps`: below the first
/// step, `energy / first.at` (0 at 0: dark); from the first step on, all
/// of it. A look whose first step is at 0, or with no steps, plays whole.
#[must_use]
pub fn intensity(steps: &[EnergyStep], energy: f32) -> f32 {
    let first = steps.iter().map(|step| step.at).fold(f32::INFINITY, f32::min);
    let energy = energy.clamp(0.0, 1.0);
    if first.is_finite() && first > 0.0 && energy < first {
        energy / first
    } else {
        1.0
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn between(a: &Params, b: &Params, t: f32) -> Params {
    Params {
        level: lerp(a.level, b.level, t),
        rate: lerp(a.rate, b.rate, t),
        size: lerp(a.size, b.size, t),
        phase: lerp(a.phase, b.phase, t),
        fade: if t < 0.5 { a.fade } else { b.fade },
    }
}

/// What `span` plays on `desk`, column by column, by the rules above.
#[must_use]
pub fn tween(span: &Span<'_>, desk: &Desk) -> Vec<CellColumn> {
    let Span { lower, upper, t } = *span;
    let fades = |column: crate::ColumnId| {
        desk.column(column)
            .is_some_and(|c| matches!(c.family, Family::Intensity | Family::Fx))
    };
    let mut out: Vec<CellColumn> = Vec::new();
    for a in &lower.columns {
        match upper.columns.iter().find(|b| b.column == a.column) {
            Some(b) if a.live == b.live => out.push(CellColumn {
                column: a.column,
                live: a.live.clone(),
                params: between(&a.params, &b.params, t),
            }),
            Some(b) => out.push(if t < 0.5 { a.clone() } else { b.clone() }),
            None if fades(a.column) => out.push(CellColumn {
                params: Params {
                    level: a.params.level * (1.0 - t),
                    ..a.params
                },
                ..a.clone()
            }),
            None if t < 0.5 => out.push(a.clone()),
            None => {}
        }
    }
    for b in upper.columns.iter().filter(|b| !lower.columns.iter().any(|a| a.column == b.column)) {
        if fades(b.column) {
            out.push(CellColumn {
                params: Params {
                    level: b.params.level * t,
                    ..b.params
                },
                ..b.clone()
            });
        } else if t >= 0.5 {
            out.push(b.clone());
        }
    }
    out
}
