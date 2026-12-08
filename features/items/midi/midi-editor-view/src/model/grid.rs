//! The grid notes snap to, in ticks.

/// The divisions the tool bar offers, by name, in ticks.
pub const DIVISIONS: [(&str, i64); 8] = [
    ("1/1", 3840),
    ("1/2", 1920),
    ("1/4", 960),
    ("1/8", 480),
    ("1/16", 240),
    ("1/32", 120),
    ("1/8T", 320),
    ("1/16T", 160),
];

/// A sixteenth: the grid an editor opens with.
pub const DEFAULT: i64 = 240;

/// The grid line nearest `at`; a grid under a tick snaps to every tick.
pub fn nearest(at: i64, grid: i64) -> i64 {
    let grid = grid.max(1);
    (at + grid / 2).div_euclid(grid) * grid
}

/// The grid line at or before `at`: the cell a press is in.
pub fn floor(at: i64, grid: i64) -> i64 {
    let grid = grid.max(1);
    at.div_euclid(grid) * grid
}

/// `at` on the nearest line when snapping, as it is when not.
pub fn snap(at: i64, grid: i64, on: bool) -> i64 {
    if on { nearest(at, grid) } else { at }
}

/// A division's name, or its ticks when it has none.
pub fn name(grid: i64) -> String {
    DIVISIONS
        .iter()
        .find(|(_, ticks)| *ticks == grid)
        .map_or_else(|| format!("{grid} ticks"), |(name, _)| (*name).to_owned())
}
