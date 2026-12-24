//! Where a fixture is among the ones an effect plays on, normalised so an
//! effect reads the same on any rig: never metres, never lamp counts
//! (docs/ignition/venues.md). In Luau, `f.side`, `f.height`, `f.depth`,
//! `f.rank`, `f.column`/`f.columns` and `f.row`/`f.rows`.
//!
//! Everything is relative to the selection: the towers an effect plays on
//! span `side` −1..1 and `height` 0..1 whether they are four towers of six
//! lamps or two trusses of eight.

use crate::frame::Fixture;

/// Fixtures closer than this across the stage stand in one column, metres.
const COLUMN_GAP: f32 = 0.3;
/// Fixtures closer than this in height hang in one row, metres.
const ROW_GAP: f32 = 0.05;

/// One fixture's place among the selection.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Place {
    /// Across the stage: −1 at the selection's lowest x (stage right), 1 at
    /// its highest, 0 at its middle (and for one fixture).
    pub side: f32,
    /// Up: 0 at the selection's lowest lamp, 1 at its highest (0.5 when all
    /// hang at one height).
    pub height: f32,
    /// Up and down stage: 0 at the selection's most downstage lamp, 1 at its
    /// most upstage (0.5 when all stand in one line).
    pub depth: f32,
    /// Its order across the stage from stage right, from 0 (ties by height,
    /// then depth, then channel).
    pub rank: usize,
    /// Which column it stands in (fixtures within [`COLUMN_GAP`] across),
    /// from 0 at stage right, and how many there are.
    pub column: usize,
    pub columns: usize,
    /// Which row it hangs in (within [`ROW_GAP`] in height), from 0 at the
    /// bottom, and how many there are.
    pub row: usize,
    pub rows: usize,
}

/// What a selection's places were worked out from: each fixture's channel
/// and place, so they are worked out again only when it changes.
pub(crate) fn key(fixtures: &[Fixture<'_>]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bits: u64| {
        hash ^= bits;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    };
    for fixture in fixtures {
        mix(u64::from(fixture.chan));
        for v in fixture.place {
            mix(u64::from(v.to_bits()));
        }
    }
    mix(fixtures.len() as u64);
    hash
}

/// Each of `fixtures`' places, in their order.
#[must_use]
pub fn places(fixtures: &[Fixture<'_>]) -> Vec<Place> {
    let span = |axis: usize| {
        let (low, high) = fixtures.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), f| {
            (lo.min(f.place[axis]), hi.max(f.place[axis]))
        });
        if fixtures.is_empty() { (0.0, 0.0) } else { (low, high) }
    };
    let ((x0, x1), (y0, y1), (z0, z1)) = (span(0), span(1), span(2));
    let unit = |v: f32, lo: f32, hi: f32| if hi - lo > 1e-3 { (v - lo) / (hi - lo) } else { 0.5 };
    let columns = clusters(fixtures.iter().map(|f| f.place[0]), COLUMN_GAP);
    let rows = clusters(fixtures.iter().map(|f| f.place[2]), ROW_GAP);
    let mut order: Vec<usize> = (0..fixtures.len()).collect();
    order.sort_by(|a, b| {
        let (fa, fb) = (&fixtures[*a], &fixtures[*b]);
        fa.place[0]
            .total_cmp(&fb.place[0])
            .then(fa.place[2].total_cmp(&fb.place[2]))
            .then(fa.place[1].total_cmp(&fb.place[1]))
            .then(fa.chan.cmp(&fb.chan))
    });
    let mut out: Vec<Place> = fixtures
        .iter()
        .map(|f| Place {
            side: unit(f.place[0], x0, x1) * 2.0 - 1.0,
            height: unit(f.place[2], z0, z1),
            depth: unit(f.place[1], y0, y1),
            rank: 0,
            column: which(&columns, f.place[0], COLUMN_GAP),
            columns: columns.len(),
            row: which(&rows, f.place[2], ROW_GAP),
            rows: rows.len(),
        })
        .collect();
    if fixtures.len() == 1 {
        out[0].side = 0.0;
    }
    for (rank, at) in order.into_iter().enumerate() {
        out[at].rank = rank;
    }
    out
}

/// The values `of`, grouped where each is within `gap` of the last: each
/// group's lowest, in order.
fn clusters(of: impl Iterator<Item = f32>, gap: f32) -> Vec<f32> {
    let mut all: Vec<f32> = of.collect();
    all.sort_by(f32::total_cmp);
    let mut starts: Vec<f32> = Vec::new();
    let mut last = f32::NEG_INFINITY;
    for v in all {
        if v - last > gap {
            starts.push(v);
        }
        last = v;
    }
    starts
}

/// The group `v` falls in.
fn which(starts: &[f32], v: f32, gap: f32) -> usize {
    starts.iter().rposition(|start| *start <= v + gap * 0.01).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(chan: u32, x: f32, z: f32) -> Fixture<'static> {
        Fixture {
            chan,
            index: 0,
            count: 0,
            place: [x, 1.5, z],
            groups: &[],
            can: &[],
        }
    }

    /// The room138 towers: four columns (x −3.6, −2.05, 0.75, 2.59) of six
    /// rows (z 0.46 to 1.52).
    #[test]
    fn towers_read_as_columns_and_rows_whatever_their_metres() {
        let xs = [-3.6, -2.05, 0.75, 2.59];
        let zs = [0.46, 0.67, 0.88, 1.1, 1.31, 1.52];
        let mut rig = Vec::new();
        for (c, x) in xs.iter().enumerate() {
            for (r, z) in zs.iter().enumerate() {
                rig.push(at(u32::try_from(c * 10 + r).unwrap_or(0), *x, *z));
            }
        }
        let p = places(&rig);
        assert_eq!((p[0].column, p[0].columns, p[0].row, p[0].rows), (0, 4, 0, 6));
        assert!((p[0].side + 1.0).abs() < 1e-5 && p[0].height.abs() < 1e-5);
        let top_right = &p[23];
        assert_eq!((top_right.column, top_right.row), (3, 5));
        assert!((top_right.side - 1.0).abs() < 1e-5 && (top_right.height - 1.0).abs() < 1e-5);
        assert_eq!(top_right.rank, 23);
        // The same shape at another size and place reads the same.
        let moved: Vec<Fixture<'_>> = rig
            .iter()
            .map(|f| at(f.chan, f.place[0] * 2.0 + 5.0, f.place[2] * 3.0 + 1.0))
            .collect();
        let q = places(&moved);
        for (a, b) in p.iter().zip(&q) {
            assert!((a.side - b.side).abs() < 1e-4 && (a.height - b.height).abs() < 1e-4 && a.column == b.column && a.row == b.row);
        }
    }

    #[test]
    fn one_fixture_or_one_line_sits_in_the_middle() {
        let one = places(&[at(1, 3.0, 2.0)]);
        assert_eq!((one[0].side, one[0].height, one[0].columns, one[0].rows), (0.0, 0.5, 1, 1));
        let line = places(&[at(1, 0.0, 2.0), at(2, 1.0, 2.0)]);
        assert_eq!((line[0].side, line[1].side, line[0].height), (-1.0, 1.0, 0.5));
    }
}
