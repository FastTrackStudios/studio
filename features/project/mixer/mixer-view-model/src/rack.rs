//! The rack over the strips, as places: a column a strip, a row an insert,
//! an empty slot under them to add one. What's under a point ([`Rack::at`]),
//! where a dragged row would land ([`Rack::gap`]), and what a press let go
//! there asks for ([`released`]). The view draws the same boxes.

use effect_chains::{BlockId, Owner};
use project::ProjectState;

use crate::Edit;
use crate::{FxRow, inserts};

/// A row's height, pixels: big enough to press.
pub const ROW: f64 = 20.0;
/// How much of a row's left is its lamp, and of its right the button that
/// opens its list.
pub const LAMP: f64 = 18.0;
pub const MORE: f64 = 18.0;
/// How tall an insert's own controls are, shown under its row.
pub const CONTROLS: f64 = 96.0;
/// How far the pointer moves before a press is a drag, pixels.
pub const SLOP: f64 = 4.0;

/// One strip's inserts.
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub owner: Owner,
    pub rows: Vec<FxRow>,
    /// How many effects ours took the place of are kept in the chain: one
    /// row under the last, if any.
    pub originals: usize,
}

impl Column {
    /// `owner`'s chain, as the rack lists it.
    #[must_use]
    pub fn of(project: &ProjectState, owner: Owner) -> Column {
        Column {
            owner,
            rows: crate::fx_rows(project, owner),
            originals: crate::originals::on(project, owner).len(),
        }
    }
}

/// The rack: every strip's inserts, each strip `width` wide, the inserts in
/// `open` with their controls under them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rack {
    pub columns: Vec<Column>,
    pub width: f64,
    pub open: Vec<BlockId>,
}

/// What's under a point of the rack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    /// An insert's lamp: it's bypassed, or not.
    Lamp(BlockId),
    /// Its name: its window opened, or the row dragged.
    Name(BlockId),
    /// The button that opens its list.
    More(BlockId),
    /// What ours took the place of, folded: brought back or deleted.
    Originals(Owner),
    /// The empty slot: an effect to add.
    Add(Owner),
}

impl Rack {
    /// The two touch targets stack when the column is narrower than 88 px.
    #[must_use]
    pub fn controls_height(&self) -> f64 {
        if self.width < 88.0 { CONTROLS + 44.0 } else { CONTROLS }
    }

    fn height_of(&self, row: &FxRow) -> f64 {
        if self.open.contains(&row.slot) {
            ROW + self.controls_height()
        } else {
            ROW
        }
    }

    /// Where each of a column's rows starts, then its originals' if it keeps
    /// any, then where its empty slot does.
    #[must_use]
    pub fn tops(&self, column: &Column) -> Vec<f64> {
        let mut tops = vec![0.0];
        let kept = (column.originals > 0).then_some(ROW);
        tops.extend(
            column
                .rows
                .iter()
                .map(|row| self.height_of(row))
                .chain(kept)
                .scan(0.0, |y, height| {
                    *y += height;
                    Some(*y)
                }),
        );
        tops
    }

    /// How tall the rack is with nothing cut off: its longest column's rows
    /// and its empty slot.
    #[must_use]
    pub fn height(&self) -> f64 {
        let ends = self.columns.iter().filter_map(|column| self.tops(column).last().copied());
        ends.fold(0.0, f64::max) + ROW
    }

    fn column(&self, x: f64) -> Option<(usize, &Column)> {
        let index = (x >= 0.0 && self.width > 0.0).then(|| (x / self.width) as usize)?;
        Some((index, self.columns.get(index)?))
    }

    /// What's at `x`, `y`, the strips' own coordinates.
    #[must_use]
    pub fn at(&self, x: f64, y: f64) -> Option<Spot> {
        let (index, column) = self.column(x)?;
        let tops = self.tops(column);
        let within = |top: f64| (top..top + ROW).contains(&y);
        let row = tops.iter().position(|top| within(*top))?;
        let Some(insert) = column.rows.get(row) else {
            let is_kept = row == column.rows.len() && column.originals > 0;
            return Some(if is_kept {
                Spot::Originals(column.owner)
            } else {
                Spot::Add(column.owner)
            });
        };
        let x = x - index as f64 * self.width;
        Some(match x {
            x if x < LAMP => Spot::Lamp(insert.slot),
            x if x >= self.width - MORE => Spot::More(insert.slot),
            _ => Spot::Name(insert.slot),
        })
    }

    /// The row a point is on, whatever part of it: its left, top, width and
    /// height.
    #[must_use]
    pub fn row_at(&self, x: f64, y: f64) -> Option<[f64; 4]> {
        let (index, column) = self.column(x)?;
        let top = self.tops(column).into_iter().find(|top| (*top..top + ROW).contains(&y))?;
        Some([index as f64 * self.width, top, self.width, ROW])
    }

    /// The column at `x` and the gap between its rows nearest `y`: 0 over
    /// the first, their count under the last.
    #[must_use]
    pub fn gap(&self, x: f64, y: f64) -> Option<(usize, usize)> {
        let (index, column) = self.column(x)?;
        let tops = self.tops(column);
        let middles = column.rows.iter().zip(&tops).map(|(row, top)| top + self.height_of(row) / 2.0);
        Some((index, middles.filter(|middle| y >= *middle).count()))
    }
}

/// A press on a row, held: which insert, where, and where the pointer is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Held {
    pub spot: Spot,
    pub from: (f64, f64),
    pub at: (f64, f64),
    /// It has moved far enough to be a drag; it stays one.
    pub dragging: bool,
}

impl Held {
    #[must_use]
    pub fn new(spot: Spot, at: (f64, f64)) -> Held {
        Held {
            spot,
            from: at,
            at,
            dragging: false,
        }
    }

    /// The pointer now at `at`. Only a row is dragged, not its buttons.
    #[must_use]
    pub fn moved(self, at: (f64, f64)) -> Held {
        let far = (at.0 - self.from.0).hypot(at.1 - self.from.1) > SLOP;
        Held {
            at,
            dragging: self.dragging || (far && matches!(self.spot, Spot::Name(_))),
            ..self
        }
    }
}

/// What a press let go asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Does {
    Edit(Edit),
    Open(BlockId),
    /// Insert's list, opened.
    List(BlockId),
    /// The list of effects to add, opened.
    Add(Owner),
    /// The list over the originals kept, opened.
    Originals(Owner),
}

/// What `held` let go where it is asks for: a row dragged is moved there (or,
/// `copy`, a copy of it made), a lamp pressed bypasses, a name opens its
/// window. Nothing for a button left before it's let go, or a row put back.
#[must_use]
pub fn released(rack: &Rack, project: &ProjectState, held: &Held, copy: bool) -> Option<Does> {
    if held.dragging {
        let Spot::Name(insert) = held.spot else { return None };
        let (column, place) = rack.gap(held.at.0, held.at.1)?;
        let owner = rack.columns[column].owner;
        return inserts::dropped(project, insert, owner, inserts::place_of(project, insert, owner, place), copy).map(Does::Edit);
    }
    if rack.at(held.at.0, held.at.1) != Some(held.spot) {
        return None;
    }
    match held.spot {
        Spot::Lamp(insert) => inserts::toggle_bypass(project, insert).map(Does::Edit),
        Spot::Name(insert) => Some(Does::Open(insert)),
        Spot::More(insert) => Some(Does::List(insert)),
        Spot::Add(owner) => Some(Does::Add(owner)),
        Spot::Originals(owner) => Some(Does::Originals(owner)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use track::{Track, TrackId};

    const KICK: Owner = Owner::Track(TrackId(1));
    const SNARE: Owner = Owner::Track(TrackId(2));

    fn song() -> ProjectState {
        let mut song = ProjectState::from_parts([Track::new(TrackId(1), "Kick"), Track::new(TrackId(2), "Snare")], []);
        for (owner, effect) in [(KICK, "fts:eq"), (KICK, "fts:comp"), (SNARE, "fts:gate")] {
            let Some((_, Edit::Project(add))) = inserts::add(&song, owner, effect) else {
                panic!("added")
            };
            song = song.apply(&add).expect("allowed");
        }
        song
    }

    fn rack(song: &ProjectState, open: Vec<BlockId>) -> Rack {
        Rack {
            columns: [KICK, SNARE].map(|owner| Column::of(song, owner)).to_vec(),
            width: 86.0,
            open,
        }
    }

    fn does(song: &ProjectState, from: (f64, f64), to: (f64, f64), copy: bool) -> Option<Does> {
        let rack = rack(song, Vec::new());
        released(&rack, song, &Held::new(rack.at(from.0, from.1)?, from).moved(to), copy)
    }

    fn names(song: &ProjectState, does: Option<Does>, owner: Owner) -> Vec<String> {
        let Some(Does::Edit(Edit::Project(action))) = does else {
            panic!("an edit: {does:?}")
        };
        crate::fx_rows(&song.apply(&action).expect("allowed"), owner)
            .into_iter()
            .map(|row| row.name)
            .collect()
    }

    #[test]
    fn a_point_is_told_which_row_it_is_on() {
        let rack = rack(&song(), Vec::new());
        assert_eq!(rack.row_at(90.0, 5.0), Some([86.0, 0.0, 86.0, ROW]), "the snare's first");
        assert_eq!(rack.row_at(40.0, ROW + 1.0), Some([0.0, ROW, 86.0, ROW]));
        assert_eq!(rack.row_at(40.0, 40.0 * ROW), None);
    }

    #[test]
    fn each_part_of_a_row_does_its_own_thing() {
        let song = song();
        let press = |x: f64, y: f64| does(&song, (x, y), (x, y), false);
        assert_eq!(press(40.0, 30.0), Some(Does::Open(BlockId(2))));
        assert_eq!(press(80.0, 10.0), Some(Does::List(BlockId(1))));
        assert_eq!(
            (press(40.0, 50.0), press(100.0, 30.0)),
            (Some(Does::Add(KICK)), Some(Does::Add(SNARE))),
            "the slot under each strip's last"
        );
        assert_eq!(
            (press(100.0, 50.0), press(300.0, 10.0)),
            (None, None),
            "under it, and past the last strip"
        );
        let Some(Does::Edit(Edit::Project(bypass))) = press(5.0, 10.0) else {
            panic!("the lamp")
        };
        assert!(!crate::fx_rows(&song.apply(&bypass).expect("allowed"), KICK)[0].enabled);
    }

    #[test]
    fn a_row_dragged_lands_between_rows_and_on_other_strips() {
        let song = song();
        assert_eq!(
            names(&song, does(&song, (40.0, 10.0), (40.0, 35.0), false), KICK),
            ["Compressor", "EQ"]
        );
        assert_eq!(names(&song, does(&song, (40.0, 10.0), (120.0, 5.0), false), SNARE), ["EQ", "Gate"]);
        assert_eq!(
            names(&song, does(&song, (40.0, 10.0), (120.0, 90.0), true), KICK),
            ["EQ", "Compressor"].map(String::from),
            "copied: it stays"
        );
        assert_eq!(does(&song, (40.0, 10.0), (40.0, 15.0), false), None, "let go on itself");
        assert_eq!(
            does(&song, (5.0, 10.0), (40.0, 35.0), false),
            None,
            "a lamp isn't dragged, and was left"
        );
        let wobble = does(&song, (40.0, 10.0), (42.0, 11.0), false);
        assert_eq!(wobble, Some(Does::Open(BlockId(1))), "a hand isn't still");
    }

    /// A chain of two layers, a guitar rig's: the rack lists one under the
    /// other, and a row stays in its own.
    #[test]
    fn a_row_dragged_past_its_layers_last_lands_at_its_end() {
        let mut song = song();
        let block = |id: &str, kind: &str| signal::Block::signal(id, kind);
        let amp = signal::Layer {
            name: "Amp".into(),
            input: vec![0, 1],
            blocks: vec![block("8", "saturation"), block("9", "gate")],
            ..Default::default()
        };
        let layer = signal::ChainAction::AddLayer { layer: amp, at: None };
        let third = signal::ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block: block("7", "delay"),
            at: None,
        };
        song = song
            .apply_all(&[inserts::effects(KICK, layer), inserts::effects(KICK, third)])
            .expect("allowed");
        let row = |n: usize| (40.0, (n as f64 + 0.5) * ROW);
        let slots = |song: &ProjectState| -> Vec<u64> { crate::fx_rows(song, KICK).iter().map(|row| row.slot.0).collect() };
        assert_eq!(slots(&song), [1, 2, 7, 8, 9]);
        // Row `n` let go just under row `under`: none when it stays.
        let after = |n: usize, under: usize| {
            let to = (40.0, (under as f64 + 0.8) * ROW);
            does(&song, row(n), to, false).map(|does| {
                let Does::Edit(Edit::Project(action)) = does else {
                    panic!("an edit: {does:?}")
                };
                slots(&song.apply(&action).expect("allowed"))
            })
        };
        assert_eq!(after(0, 2), Some(vec![2, 7, 1, 8, 9]), "the first, under its layer's last");
        assert_eq!(after(1, 2), Some(vec![1, 7, 2, 8, 9]), "the second too, not to the top");
        assert_eq!(after(1, 3), Some(vec![1, 7, 2, 8, 9]), "over the other's rows: its end");
        assert_eq!(after(2, 2), None, "the last stays the last");
        assert_eq!(after(3, 4), Some(vec![1, 2, 7, 9, 8]), "in the second layer");
        assert_eq!(after(4, 0), Some(vec![1, 2, 7, 9, 8]), "up past its layer's first: its start");
    }

    #[test]
    fn what_ours_replaced_is_one_row_under_the_rest_and_a_drag_counts_past_it() {
        let mut song = song();
        // The kick's EQ kept, off, one of ours before it.
        let off = signal::ChainAction::SetBlockUnloaded {
            layer: signal::MAIN.into(),
            block: "1".into(),
            unloaded: true,
        };
        let mut ours = signal::Block::signal("9", "saturation");
        ours.replaces = Some("1".into());
        let add = signal::ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block: ours,
            at: Some(0),
        };
        song = song
            .apply_all(&[inserts::effects(KICK, off), inserts::effects(KICK, add)])
            .expect("allowed");
        let press = |x: f64, y: f64| does(&song, (x, y), (x, y), false);
        assert_eq!(press(40.0, 10.0), Some(Does::Open(BlockId(9))));
        assert_eq!(press(40.0, 30.0), Some(Does::Open(BlockId(2))));
        assert_eq!(press(40.0, 50.0), Some(Does::Originals(KICK)));
        assert_eq!(press(40.0, 70.0), Some(Does::Add(KICK)));
        assert_eq!(rack(&song, Vec::new()).height(), 4.0 * ROW);
        let down = does(&song, (40.0, 10.0), (40.0, 35.0), false);
        assert_eq!(names(&song, down, KICK), ["Compressor", "Saturation"]);
        let up = does(&song, (40.0, 30.0), (40.0, 5.0), false);
        assert_eq!(names(&song, up, KICK), ["Compressor", "Saturation"]);
    }

    #[test]
    fn controls_shown_under_a_row_push_the_rest_down() {
        let song = song();
        let rack = rack(&song, vec![BlockId(1)]);
        assert_eq!(rack.controls_height(), CONTROLS + 44.0);
        assert_eq!(
            Rack {
                width: 88.0,
                ..rack.clone()
            }
            .controls_height(),
            CONTROLS
        );
        assert_eq!(rack.at(40.0, 30.0), None, "the controls' own");
        assert_eq!(rack.at(40.0, ROW + rack.controls_height() + 5.0), Some(Spot::Name(BlockId(2))));
        assert_eq!(rack.height(), 3.0 * ROW + rack.controls_height());
        assert_eq!(rack.gap(40.0, 30.0), Some((0, 0)));
        assert_eq!(rack.gap(40.0, 100.0), Some((0, 1)));
    }
}
