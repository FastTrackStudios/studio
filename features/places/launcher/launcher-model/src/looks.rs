//! The show's saved looks as a phone shows them: each a grid of versions,
//! ENERGY across (the desk's levels, calmest first) by FOCUS down (the
//! whole band, the lead vocalists). A cell is recorded or plays another:
//! the nearest recorded energy at its focus, then at the other (the
//! desk's rule, `playback::Look::cell`). Plain values: the app makes them
//! from the desk, and turns a [`LookPress`] into a `desk.*` or
//! `playback.*` action.

use crate::busk::Focus;

/// One saved look: its number, its name, the cells recorded.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PhoneLook {
    pub id: u32,
    pub name: String,
    /// The (energy, focus) of each cell recorded.
    pub recorded: Vec<(usize, Focus)>,
    /// Its changes to the live FX palettes: each kind's tags added and
    /// those whose carriers it leaves out.
    pub fx: Vec<(crate::live_fx::FxKind, Vec<String>, Vec<String>)>,
}

/// One cell of a look's grid, as drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    /// Recorded here.
    Recorded,
    /// Plays the cell recorded at this energy and focus.
    Borrows(usize, Focus),
    /// Nothing recorded anywhere.
    Empty,
}

impl PhoneLook {
    #[must_use]
    pub fn is_recorded(&self, energy: usize, focus: Focus) -> bool {
        self.recorded.contains(&(energy, focus))
    }

    /// The cell that plays at `energy` and `focus`: that one when it's
    /// recorded, else the nearest recorded energy at the same focus (the
    /// calmer of two as near), else the same at the other focus.
    #[must_use]
    pub fn plays(&self, energy: usize, focus: Focus) -> Option<(usize, Focus)> {
        let nearest = |focus: Focus| self.recorded.iter().copied().filter(|(_, each)| *each == focus).min_by_key(|(at, _)| (at.abs_diff(energy), *at));
        nearest(focus).or_else(|| nearest(focus.other()))
    }

    /// The cell at `energy` and `focus` as drawn.
    #[must_use]
    pub fn cell(&self, energy: usize, focus: Focus) -> Cell {
        match self.plays(energy, focus) {
            Some(found) if found == (energy, focus) => Cell::Recorded,
            Some((at, from)) => Cell::Borrows(at, from),
            None => Cell::Empty,
        }
    }
}

/// A name for a new look not among `taken`: "Look 1", "Look 2"…
#[must_use]
pub fn new_name(taken: &[PhoneLook]) -> String {
    (1..).map(|n| format!("Look {n}")).find(|name| taken.iter().all(|look| look.name != *name)).unwrap_or_default()
}

/// A press on the Looks page.
#[derive(Debug, Clone, PartialEq)]
pub enum LookPress {
    /// A new look of this name, nothing recorded.
    New(String),
    /// What's live on the desk stored in `look` at `energy` and `focus`.
    Record { look: u32, energy: usize, focus: Focus },
    /// Nothing recorded at `energy` and `focus`.
    Clear { look: u32, energy: usize, focus: Focus },
    Rename { look: u32, name: String },
    Delete { look: u32 },
    /// The tags `look` adds to the `kind` palette and those it leaves out.
    Fx { look: u32, kind: crate::live_fx::FxKind, include: Vec<String>, exclude: Vec<String> },
}

impl PhoneLook {
    /// What it adds to and leaves out of the `kind` palette.
    #[must_use]
    pub fn fx_of(&self, kind: crate::live_fx::FxKind) -> (Vec<String>, Vec<String>) {
        self.fx.iter().find(|(each, _, _)| *each == kind).map(|(_, include, exclude)| (include.clone(), exclude.clone())).unwrap_or_default()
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
        if desk_selects { flip(&mut exclude) } else { flip(&mut include) }
        LookPress::Fx { look: self.id, kind, include, exclude }
    }
}
