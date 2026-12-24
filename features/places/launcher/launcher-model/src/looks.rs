//! The show's saved looks as a phone shows them. A look has its own
//! energy steps along the energy fader (a name and a place each, any
//! number, evenly by default and movable); its grid is those steps across
//! by the five focus steps down. A cell is recorded, or tweened from the
//! recorded cells either side, or empty (the desk's rule,
//! `playback::Look::state`). Plain values: the app makes them from the
//! desk, and turns a [`LookPress`] into a `desk.*` action.

use crate::busk::Focus;

/// One energy step: its number (what its cells are recorded at), its
/// name, its place on the fader, 0 to 1.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Step {
    pub id: u8,
    pub name: String,
    pub at: f32,
}

/// One saved look: its number, its name, its steps (in order along the
/// fader), the cells recorded.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct PhoneLook {
    pub id: u32,
    pub name: String,
    pub steps: Vec<Step>,
    /// The (step, focus) of each cell recorded.
    pub recorded: Vec<(u8, Focus)>,
    /// Its changes to the live FX palettes: each kind's tags added and
    /// those whose carriers it leaves out.
    pub fx: Vec<(crate::live_fx::FxKind, Vec<String>, Vec<String>)>,
}

/// One cell of a look's grid, as drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Cell {
    /// Recorded here.
    Recorded,
    /// Not recorded: the fader tweens over it from recorded cells.
    Tweened,
    /// Nothing recorded anywhere.
    Empty,
}

/// Where a desk look's first step sits (the desk's rule,
/// `playback::FIRST_STEP_AT`): above 0, so 0 is dark and nudging the
/// energy fader up fades the look in.
pub const FIRST_STEP_AT: f32 = 0.2;

/// Steps named `names`, evenly along the fader from [`FIRST_STEP_AT`] to 1
/// (one step sits at [`FIRST_STEP_AT`]).
#[must_use]
pub fn evenly(names: &[String]) -> Vec<Step> {
    let last = names.len().saturating_sub(1).max(1) as f32;
    names
        .iter()
        .enumerate()
        .map(|(n, name)| Step {
            id: n as u8,
            name: name.clone(),
            at: FIRST_STEP_AT + (1.0 - FIRST_STEP_AT) * n as f32 / last,
        })
        .collect()
}

impl PhoneLook {
    #[must_use]
    pub fn is_recorded(&self, step: u8, focus: Focus) -> bool {
        self.recorded.contains(&(step, focus))
    }

    /// A cell as drawn.
    #[must_use]
    pub fn cell(&self, step: u8, focus: Focus) -> Cell {
        if self.is_recorded(step, focus) {
            Cell::Recorded
        } else if self.recorded.is_empty() {
            Cell::Empty
        } else {
            Cell::Tweened
        }
    }

    /// The recorded steps either side of `energy` at `focus`, and how far
    /// between: (lower, upper, t); past the ends, the end twice.
    #[must_use]
    pub fn span(&self, energy: f32, focus: Focus) -> Option<(u8, u8, f32)> {
        let at: Vec<&Step> = self.steps.iter().filter(|step| self.is_recorded(step.id, focus)).collect();
        let (first, last) = (*at.first()?, *at.last()?);
        let energy = energy.clamp(0.0, 1.0);
        if energy <= first.at {
            return Some((first.id, first.id, 0.0));
        }
        if energy >= last.at {
            return Some((last.id, last.id, 0.0));
        }
        let upper = at.iter().position(|step| step.at >= energy)?;
        let (lo, hi) = (at[upper - 1], at[upper]);
        Some((lo.id, hi.id, if hi.at > lo.at { (energy - lo.at) / (hi.at - lo.at) } else { 0.0 }))
    }

    /// The step nearest `energy`: what the fader shows and Record records.
    #[must_use]
    pub fn nearest(&self, energy: f32) -> Option<&Step> {
        self.steps
            .iter()
            .min_by(|a, b| (a.at - energy).abs().total_cmp(&(b.at - energy).abs()))
    }

    /// What the energy fader reads at `energy`: the nearest step's name;
    /// below the first step (the fader is also the intensity: the look
    /// fades to dark at 0), the first step and how much of it, `Glow 45%`.
    #[must_use]
    pub fn label(&self, energy: f32) -> String {
        let Some(first) = self.steps.iter().min_by(|a, b| a.at.total_cmp(&b.at)) else {
            return String::new();
        };
        let fade = intensity(&self.steps, energy);
        if fade < 1.0 {
            return format!("{} {}%", first.name, (fade * 100.0).round());
        }
        self.nearest(energy).map(|step| step.name.clone()).unwrap_or_default()
    }

    /// Its steps with one more named `name`, all evenly along the fader.
    #[must_use]
    pub fn step_added(&self, name: &str) -> Vec<Step> {
        let id = (0..=u8::MAX)
            .find(|id| self.steps.iter().all(|step| step.id != *id))
            .unwrap_or(u8::MAX);
        let mut steps = self.steps.clone();
        steps.push(Step {
            id,
            name: name.to_owned(),
            at: 1.0,
        });
        respaced(steps)
    }

    /// Its steps less `id`, evenly (its cells go with it).
    #[must_use]
    pub fn step_removed(&self, id: u8) -> Vec<Step> {
        respaced(self.steps.iter().filter(|step| step.id != id).cloned().collect())
    }

    /// Its steps with `id` named `name`.
    #[must_use]
    pub fn step_renamed(&self, id: u8, name: &str) -> Vec<Step> {
        self.steps
            .iter()
            .map(|step| {
                if step.id == id {
                    Step {
                        name: name.to_owned(),
                        ..step.clone()
                    }
                } else {
                    step.clone()
                }
            })
            .collect()
    }

    /// Its steps with `id` at `at`, held between its neighbours.
    #[must_use]
    pub fn step_moved(&self, id: u8, at: f32) -> Vec<Step> {
        let Some(n) = self.steps.iter().position(|step| step.id == id) else {
            return self.steps.clone();
        };
        let low = if n == 0 { 0.0 } else { self.steps[n - 1].at };
        let high = self.steps.get(n + 1).map_or(1.0, |step| step.at);
        let mut steps = self.steps.clone();
        steps[n].at = at.clamp(low, high);
        steps
    }

    /// Its steps with `id` swapped with the one `by` places on (its
    /// recordings keep its name, the places stay where they were).
    #[must_use]
    pub fn step_reordered(&self, id: u8, by: isize) -> Vec<Step> {
        let Some(n) = self.steps.iter().position(|step| step.id == id) else {
            return self.steps.clone();
        };
        let other = n.saturating_add_signed(by).min(self.steps.len() - 1);
        let mut steps = self.steps.clone();
        let (a, b) = (steps[n].at, steps[other].at);
        steps[n].at = b;
        steps[other].at = a;
        steps.swap(n, other);
        steps
    }
}

/// How much of a look plays at `energy` on its `steps` (the desk's rule,
/// `playback::intensity`): below the first step `energy / first.at`, dark
/// at 0; from the first step on, all of it.
#[must_use]
pub fn intensity(steps: &[Step], energy: f32) -> f32 {
    let first = steps.iter().map(|step| step.at).fold(f32::INFINITY, f32::min);
    let energy = energy.clamp(0.0, 1.0);
    if first.is_finite() && first > 0.0 && energy < first {
        energy / first
    } else {
        1.0
    }
}

/// `steps` in their order, evenly along the fader.
fn respaced(steps: Vec<Step>) -> Vec<Step> {
    let names: Vec<String> = steps.iter().map(|step| step.name.clone()).collect();
    steps
        .into_iter()
        .zip(evenly(&names))
        .map(|(step, even)| Step { at: even.at, ..step })
        .collect()
}

/// A name for a new look not among `taken`: "Look 1", "Look 2"…
#[must_use]
pub fn new_name(taken: &[PhoneLook]) -> String {
    (1..)
        .map(|n| format!("Look {n}"))
        .find(|name| taken.iter().all(|look| look.name != *name))
        .unwrap_or_default()
}

/// A press on the Looks page.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum LookPress {
    /// A new look of this name, nothing recorded.
    New(String),
    /// What's live on the desk stored in `look` at `step` and `focus`.
    Record {
        look: u32,
        step: u8,
        focus: Focus,
    },
    /// Nothing recorded at `step` and `focus`.
    Clear {
        look: u32,
        step: u8,
        focus: Focus,
    },
    Rename {
        look: u32,
        name: String,
    },
    Delete {
        look: u32,
    },
    /// `look`'s energy steps.
    Steps {
        look: u32,
        steps: Vec<Step>,
    },
    /// The tags `look` adds to the `kind` palette and those it leaves out.
    Fx {
        look: u32,
        kind: crate::live_fx::FxKind,
        include: Vec<String>,
        exclude: Vec<String>,
    },
}

impl PhoneLook {
    /// What it adds to and leaves out of the `kind` palette.
    #[must_use]
    pub fn fx_of(&self, kind: crate::live_fx::FxKind) -> (Vec<String>, Vec<String>) {
        self.fx
            .iter()
            .find(|(each, _, _)| *each == kind)
            .map(|(_, include, exclude)| (include.clone(), exclude.clone()))
            .unwrap_or_default()
    }

    /// The press that turns `tag` of the `kind` palette in it: a tag the
    /// desk selects, left out or back; one it doesn't, added or not.
    #[must_use]
    pub fn toggle(&self, kind: crate::live_fx::FxKind, tag: &str, desk_selects: bool) -> LookPress {
        let (mut include, mut exclude) = self.fx_of(kind);
        let flip = |list: &mut Vec<String>| match list.iter().position(|each| each == tag) {
            Some(at) => {
                list.remove(at);
            }
            None => list.push(tag.to_owned()),
        };
        if desk_selects {
            flip(&mut exclude)
        } else {
            flip(&mut include)
        }
        LookPress::Fx {
            look: self.id,
            kind,
            include,
            exclude,
        }
    }
}
