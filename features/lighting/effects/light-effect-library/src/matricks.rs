//! MAtricks: how a selection is cut and how a value spreads across it
//! (grandMA3's MAtricks pool object), as a named preset any effect can be
//! played with.
//!
//! A preset is a library file returning `{ matricks = { … } }`:
//!
//! ```lua
//! return {
//!   about = "two wings, a block of two, phase out to the ends",
//!   matricks = {
//!     block = 2, group = 0, wings = 2, interleave = 0, shuffle = 0,
//!     grid = "place",                         -- or "index"
//!     phase = { from = 0, to = 360 },          -- degrees
//!     fade  = { from = 0, to = 1 },            -- seconds
//!     delay = { from = 0, to = 0.5 },          -- seconds
//!     speed = { from = 1, to = 2 },            -- times the effect's speed
//!   },
//! }
//! ```
//!
//! The runtime does the cutting ([`Matricks::distribute`]); the effects
//! stay files and read the result off each fixture (`fixture.phase`,
//! `fixture.grid`, `fixture.fade`…).

use serde::{Deserialize, Serialize};

use crate::frame::Fixture;

/// A value spread from the first unit to the last.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct FromTo {
    pub from: f32,
    pub to: f32,
}

impl FromTo {
    /// The value at `t`, 0 at the first unit and 1 at the last.
    #[must_use]
    pub fn at(self, t: f32) -> f32 {
        (self.to - self.from).mul_add(t, self.from)
    }
}

/// Where the grid comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum GridFrom {
    /// The selection's order (and `interleave` for rows).
    #[default]
    Index,
    /// Each fixture's place in the room: X, Y and Z in metres.
    Place,
}

/// A MAtricks preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Matricks {
    /// Neighbours that move as one: units of this many.
    pub block: usize,
    /// The selection cut into groups of this many units; the spread
    /// restarts in each.
    pub group: usize,
    /// The selection cut into this many wings, every other one mirrored.
    pub wings: usize,
    /// Rows of this many: a line of fixtures as a grid, X across a row
    /// and Y down the rows.
    pub interleave: usize,
    /// A seed: the order shuffled, the same way every time (0 is none).
    pub shuffle: u32,
    pub grid: GridFrom,
    pub phase: Option<FromTo>,
    pub fade: Option<FromTo>,
    pub delay: Option<FromTo>,
    pub speed: Option<FromTo>,
}

/// One fixture's place in the distribution.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Default)]
pub struct Cell {
    /// Its unit along X after the cutting, and how many units there are
    /// in its group (or wing).
    pub unit: usize,
    pub units: usize,
    /// X, Y and Z on the grid, each 0 to 1.
    pub grid: [f32; 3],
    /// Phase in degrees, fade and delay in seconds, speed a multiple.
    pub phase: f32,
    pub fade: f32,
    pub delay: f32,
    pub speed: f32,
}

impl Matricks {
    /// Each fixture's cell, in the order given. `default_phase` is the
    /// effect's own phase spread, used where the preset sets none.
    #[must_use]
    pub fn distribute(&self, fixtures: &[Fixture<'_>], default_phase: Option<FromTo>) -> Vec<Cell> {
        let n = fixtures.len();
        let mut cells = vec![Cell::default(); n];
        if n == 0 {
            return cells;
        }
        let order = self.order(fixtures);
        let (rows_x, rows_y) = self.rows(n);
        let bounds = Bounds::of(fixtures);
        for (rank, &at) in order.iter().enumerate() {
            let (x_rank, y_rank) = if self.interleave > 0 {
                (rank % rows_x, rank / rows_x)
            } else {
                (rank, 0)
            };
            let (unit, units) = self.cut(x_rank, rows_x);
            let t = fraction(unit, units);
            let grid = match self.grid {
                GridFrom::Index => [fraction(x_rank, rows_x), fraction(y_rank, rows_y), 0.0],
                GridFrom::Place => bounds.fractions(fixtures.get(at).map_or([0.0; 3], |f| f.place)),
            };
            if let Some(cell) = cells.get_mut(at) {
                *cell = Cell {
                    unit,
                    units,
                    grid,
                    phase: self.phase.or(default_phase).map_or(0.0, |p| p.at(t)),
                    fade: self.fade.map_or(0.0, |p| p.at(t)),
                    delay: self.delay.map_or(0.0, |p| p.at(t)),
                    speed: self.speed.map_or(1.0, |p| p.at(t)),
                };
            }
        }
        cells
    }

    /// The selection's order: by X in the room for a placed grid, then
    /// shuffled when asked.
    fn order(&self, fixtures: &[Fixture<'_>]) -> Vec<usize> {
        let mut order: Vec<usize> = (0..fixtures.len()).collect();
        if self.grid == GridFrom::Place {
            order.sort_by(|a, b| {
                let (pa, pb) = (
                    fixtures.get(*a).map_or([0.0; 3], |f| f.place),
                    fixtures.get(*b).map_or([0.0; 3], |f| f.place),
                );
                pa[1].total_cmp(&pb[1]).reverse().then(pa[0].total_cmp(&pb[0]))
            });
        }
        if self.shuffle != 0 {
            // A small LCG, so the shuffle is the same every frame and on
            // every machine.
            let mut state = u64::from(self.shuffle);
            for i in (1..order.len()).rev() {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let j = usize::try_from((state >> 33) % (u64::try_from(i).unwrap_or(1) + 1)).unwrap_or(0);
                order.swap(i, j);
            }
        }
        order
    }

    /// Fixtures across a row, and rows.
    const fn rows(&self, n: usize) -> (usize, usize) {
        if self.interleave > 0 {
            (self.interleave, n.div_ceil(self.interleave))
        } else {
            (n, 1)
        }
    }

    /// The unit `x` falls in after block, group and wings, and how many
    /// units its run has.
    fn cut(&self, x: usize, across: usize) -> (usize, usize) {
        let block = self.block.max(1);
        let (mut unit, mut units) = (x / block, across.div_ceil(block));
        if self.group > 0 {
            units = self.group.min(units);
            unit %= self.group;
        }
        if self.wings > 1 {
            let per = units.div_ceil(self.wings).max(1);
            let wing = unit / per;
            let within = unit % per;
            unit = if wing % 2 == 1 {
                per.saturating_sub(1).saturating_sub(within)
            } else {
                within
            };
            units = per;
        }
        (unit, units)
    }
}

/// `i` of `n` as 0 to 1.
fn fraction(i: usize, n: usize) -> f32 {
    if n < 2 {
        return 0.0;
    }
    let (i, last) = (u16::try_from(i).unwrap_or(u16::MAX), u16::try_from(n - 1).unwrap_or(u16::MAX));
    f32::from(i) / f32::from(last)
}

/// The room the fixtures span.
struct Bounds {
    low: [f32; 3],
    high: [f32; 3],
}

impl Bounds {
    fn of(fixtures: &[Fixture<'_>]) -> Self {
        let mut low = [f32::INFINITY; 3];
        let mut high = [f32::NEG_INFINITY; 3];
        for f in fixtures {
            for (axis, value) in f.place.iter().enumerate() {
                if let (Some(l), Some(h)) = (low.get_mut(axis), high.get_mut(axis)) {
                    *l = l.min(*value);
                    *h = h.max(*value);
                }
            }
        }
        Self { low, high }
    }

    fn fractions(&self, place: [f32; 3]) -> [f32; 3] {
        let mut out = [0.0; 3];
        for (axis, slot) in out.iter_mut().enumerate() {
            let (l, h, v) = (self.low.get(axis), self.high.get(axis), place.get(axis));
            if let (Some(l), Some(h), Some(v)) = (l, h, v)
                && h - l > f32::EPSILON
            {
                *slot = (v - l) / (h - l);
            }
        }
        out
    }
}

/// The preset as the show's trick preset, for recipe effects (the show's
/// own evaluator spreads those). `interleave` and a placed grid have no
/// trick of their own there: a placed grid spreads by metres.
#[must_use]
pub fn to_trick_preset(m: &Matricks) -> light_show::library::TrickPreset {
    use light_patch::Trick;
    let mut tricks = Vec::new();
    if m.shuffle != 0 {
        tricks.push(Trick::Shuffle(m.shuffle));
    }
    if m.block > 1 {
        tricks.push(Trick::Block(m.block));
    }
    if m.group > 1 {
        tricks.push(Trick::Group(m.group));
    }
    if m.wings > 1 {
        tricks.push(Trick::Wings(m.wings));
    }
    let span = |p: Option<FromTo>| p.map(|p| light_show::library::FromTo { from: p.from, to: p.to });
    light_show::library::TrickPreset {
        tricks,
        phase: span(m.phase),
        fade: span(m.fade),
        delay: span(m.delay),
        speed: span(m.speed),
        spread_by: (m.grid == GridFrom::Place).then_some(light_show::step::SpreadBy::Metres),
        ..Default::default()
    }
}
