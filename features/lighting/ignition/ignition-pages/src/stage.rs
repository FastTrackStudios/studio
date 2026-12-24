//! Where the heads aim, on a drawn stage: each position preset that is a
//! point in the room is a key where that point is, upstage at the top.

use dioxus::prelude::*;
use launcher_model::desk::{DeskEntry, Family, StagePoint};

use crate::groups::{Hands, Palette};

/// The stage's keys across and up it: as many as a thumb can tell apart.
const ACROSS: usize = 5;
const DEEP: usize = 3;

/// A seat for each of `points`: its column and row (0 upstage), the free
/// one nearest to where it is, so none is under another. None: no seat left.
#[must_use]
pub fn seats(points: &[StagePoint]) -> Vec<Option<(usize, usize)>> {
    // The centre line stays in the middle, however lopsided the points are.
    let wide = points.iter().map(|point| point.across.abs()).fold(1.0, f32::max);
    let (up, down) = points
        .iter()
        .fold((f32::MAX, f32::MIN), |(up, down), point| (up.min(point.down), down.max(point.down)));
    let want = |point: &StagePoint| {
        let across = (point.across / wide + 1.0) / 2.0 * (ACROSS - 1) as f32;
        let deep = if down - up < 0.5 {
            (DEEP - 1) as f32 / 2.0
        } else {
            (point.down - up) / (down - up) * (DEEP - 1) as f32
        };
        (across, deep)
    };
    let mut taken = [[false; ACROSS]; DEEP];
    points
        .iter()
        .map(|point| {
            let (x, y) = want(point);
            let far = |(col, row): (usize, usize)| (col as f32 - x).powi(2) + (row as f32 - y).powi(2);
            let free = (0..DEEP)
                .flat_map(|row| (0..ACROSS).map(move |col| (col, row)))
                .filter(|(col, row)| !taken[*row][*col]);
            let seat = free.min_by(|a, b| far(*a).total_cmp(&far(*b)))?;
            taken[seat.1][seat.0] = true;
            Some(seat)
        })
        .collect()
}

/// The positions the picked groups have: the points on the stage, the rest
/// (Home, Fan out…) as words under it.
#[component]
pub fn Positions(hands: Hands) -> Element {
    let desk = hands.desk.read();
    let entries = desk.entries(&hands.picked.read(), Family::Position);
    let points: Vec<StagePoint> = desk
        .stage
        .iter()
        .filter(|point| entries.iter().any(|entry| entry.name == point.name))
        .cloned()
        .collect();
    let seated: Vec<(String, (usize, usize))> = points
        .iter()
        .zip(seats(&points))
        .filter_map(|(point, seat)| Some((point.name.clone(), seat?)))
        .collect();
    let seat_of = |entry: &DeskEntry| seated.iter().find(|(name, _)| *name == entry.name).map(|(_, seat)| *seat);
    let (on_stage, words): (Vec<DeskEntry>, Vec<DeskEntry>) = entries.into_iter().partition(|entry| seat_of(entry).is_some());
    let count = on_stage.len();
    rsx! {
        if count > 0 {
            div { class: "gn-plan", "data-stage-plan": "{count}",
                for entry in on_stage {
                    if let Some((col, row)) = seat_of(&entry) {
                        div { key: "{entry.name}", class: "gn-spot", style: "grid-column:{col + 1}; grid-row:{row + 1};", Palette { hands, family: Family::Position, entry } }
                    }
                }
            }
        }
        if !words.is_empty() {
            div { class: if seated.is_empty() { "gn-palettes k-word two" } else { "gn-palettes k-word under" }, "data-desk-family": "{Family::Position.name()}",
                for entry in words {
                    Palette { key: "{entry.id}", hands, family: Family::Position, entry }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &str, across: f32, down: f32) -> StagePoint {
        StagePoint {
            name: name.to_owned(),
            across,
            down,
        }
    }

    #[test]
    fn each_point_sits_where_it_is() {
        let points = [
            at("Drums", 0.0, -2.0),
            at("Singer", 0.0, 2.0),
            at("Keys", -4.0, 0.0),
            at("Bass", 4.0, 0.0),
        ];
        assert_eq!(seats(&points), [Some((2, 0)), Some((2, 2)), Some((0, 1)), Some((4, 1))]);
    }

    #[test]
    fn points_close_together_are_beside_each_other() {
        let points: Vec<StagePoint> = (0..4).map(|n| at(&n.to_string(), 0.0, 0.1 * n as f32)).collect();
        let seats = seats(&points);
        for (n, seat) in seats.iter().enumerate() {
            assert!(seat.is_some() && !seats[..n].contains(seat), "{seats:?}");
        }
        assert_eq!(seats[0], Some((2, 1)));
    }

    #[test]
    fn a_full_stage_leaves_the_rest_as_words() {
        let points: Vec<StagePoint> = (0..17).map(|n| at(&n.to_string(), n as f32, 0.0)).collect();
        assert_eq!(seats(&points).iter().flatten().count(), ACROSS * DEEP);
    }
}
