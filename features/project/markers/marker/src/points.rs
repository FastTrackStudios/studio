//! Points of interest: a playlist of places in the song to check. What
//! came up while editing (a kick a sixteenth off, a dropout in the
//! overheads) is marked where it is with a note, stepped through one after
//! another, and ticked off once it's right.
//!
//! Old Studio: `studio-engine/src/poi.rs` at `6985ad98f` (`POI_*`), kept in
//! the song's extension state and undone with the rest: document state.
//! **Which one was stepped to last** (old `current`) is one device's view,
//! not the document's: it lives with the device's view state, and
//! [`PointsOfInterest::step_from`] is how a front end finds the next.
//! Stepping (`POI_STEP`) is that function, then `timeline.set_edit_cursor`.

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::MarkId;

/// Nearer than this to where the cursor is (seconds) is where it is, not
/// after or before it (old `step_from`'s `SAME`).
pub const SAME_PLACE: f64 = 0.005;

/// A place to check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PointOfInterest {
    pub id: MarkId,
    /// Seconds from the start.
    pub at: f64,
    /// What there is to check.
    #[serde(default)]
    pub note: String,
    /// Checked and right.
    #[serde(default)]
    pub done: bool,
}

/// The song's points of interest, in time order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PointsOfInterest {
    points: Vec<PointOfInterest>,
}

impl PointsOfInterest {
    /// The points a merged document or an importer holds: a repeated id
    /// keeps its first, a place that isn't a number is dropped, in time order.
    pub fn from_parts(points: impl IntoIterator<Item = PointOfInterest>) -> PointsOfInterest {
        let mut list = PointsOfInterest::default();
        for point in points {
            if point.at.is_finite() && list.point(point.id).is_none() {
                list.points.push(point);
            }
        }
        list.sort();
        list
    }

    /// Every point, in time order (old `POI_LIST`).
    pub fn points(&self) -> &[PointOfInterest] {
        &self.points
    }

    pub fn point(&self, id: MarkId) -> Option<&PointOfInterest> {
        self.points.iter().find(|point| point.id == id)
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// The one to step to from `here`: the next after it (`forward`) or
    /// the one before, only the open ones when `open` (old `POI_STEP`, `{`
    /// and `}`).
    pub fn step_from(&self, here: f64, forward: bool, open: bool) -> Option<&PointOfInterest> {
        let mut candidates = self.points.iter().filter(|point| !(open && point.done));
        if forward {
            candidates.find(|point| point.at > here + SAME_PLACE)
        } else {
            candidates.rfind(|point| point.at < here - SAME_PLACE)
        }
    }

    fn sort(&mut self) {
        self.points.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.id.cmp(&b.id)));
    }

    fn point_mut(&mut self, id: MarkId) -> Result<&mut PointOfInterest, PointOfInterestError> {
        self.points
            .iter_mut()
            .find(|point| point.id == id)
            .ok_or(PointOfInterestError::NoSuchPoint { id })
    }

    /// The points after `action`, or why it's refused.
    pub fn apply(&self, action: &PointOfInterestAction) -> Result<PointsOfInterest, PointOfInterestError> {
        let mut next = self.clone();
        match action {
            PointOfInterestAction::AddPointOfInterest { point } => {
                check_time(point.at)?;
                if self.point(point.id).is_some() {
                    return Err(PointOfInterestError::PointExists { id: point.id });
                }
                next.points.push(point.clone());
            }
            PointOfInterestAction::MovePointOfInterest { id, at } => {
                check_time(*at)?;
                next.point_mut(*id)?.at = *at;
            }
            PointOfInterestAction::SetPointOfInterestNote { id, note } => next.point_mut(*id)?.note.clone_from(note),
            PointOfInterestAction::SetPointOfInterestDone { id, done } => next.point_mut(*id)?.done = *done,
            PointOfInterestAction::RemovePointsOfInterest { ids } => {
                if let Some(id) = ids.iter().find(|id| self.point(**id).is_none()) {
                    return Err(PointOfInterestError::NoSuchPoint { id: *id });
                }
                next.points.retain(|point| !ids.contains(&point.id));
            }
            PointOfInterestAction::RemoveDonePointsOfInterest => next.points.retain(|point| !point.done),
        }
        next.sort();
        Ok(next)
    }
}

fn check_time(at: f64) -> Result<(), PointOfInterestError> {
    if at.is_finite() {
        Ok(())
    } else {
        Err(PointOfInterestError::NotATime { at })
    }
}

/// Everything anyone can do to the points of interest. As JSON
/// `{"action": "set_point_of_interest_done", "id": 4, "done": true}`.
///
/// Old `POI_EDIT` changed several fields at once and `POI_TOGGLE` flipped
/// `done`: here each field is its own action (a toggle is
/// `set_point_of_interest_done` with the other value), and an edit of
/// several is those actions as one step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PointOfInterestAction {
    /// Mark a place to check (old `POI_ADD`).
    AddPointOfInterest { point: PointOfInterest },
    /// Move a point to `at` seconds.
    MovePointOfInterest { id: MarkId, at: f64 },
    /// Change what a point says to check.
    SetPointOfInterestNote { id: MarkId, note: String },
    /// Tick a point off, or open it again (old `POI_TOGGLE`, `POI_EDIT`'s `done`).
    SetPointOfInterestDone { id: MarkId, done: bool },
    /// Take points off the list (old `POI_REMOVE` with `ids`). Every one
    /// must be there.
    RemovePointsOfInterest { ids: Vec<MarkId> },
    /// Take every done point off the list (old `POI_REMOVE` with `done`).
    RemoveDonePointsOfInterest,
}

/// Why a point of interest action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum PointOfInterestError {
    #[error("there's no point of interest {}", id.0)]
    NoSuchPoint { id: MarkId },
    #[error("point of interest {} already exists", id.0)]
    PointExists { id: MarkId },
    #[error("{at} isn't a time")]
    NotATime { at: f64 },
}

/// The JSON Schema of [`PointOfInterestAction`].
pub fn point_of_interest_action_schema() -> schemars::Schema {
    schemars::schema_for!(PointOfInterestAction)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use alloc::{string::ToString, vec};

    use super::{PointOfInterestAction::*, *};

    fn point(id: u64, at: f64, done: bool) -> PointOfInterest {
        PointOfInterest {
            id: MarkId(id),
            at,
            note: "check".to_string(),
            done,
        }
    }

    /// 1 at 10 (open), 2 at 20 (done), 3 at 30 (open).
    fn list() -> PointsOfInterest {
        PointsOfInterest::from_parts([
            point(3, 30.0, false),
            point(1, 10.0, false),
            point(2, 20.0, true),
            point(1, 5.0, false),
        ])
    }

    fn order(points: &PointsOfInterest) -> Vec<u64> {
        points.points().iter().map(|point| point.id.0).collect()
    }

    #[test]
    fn from_parts_keeps_the_first_of_an_id_in_time_order() {
        assert_eq!(order(&list()), [1, 2, 3]);
        assert_eq!(list().point(MarkId(1)).unwrap().at, 10.0);
    }

    #[test]
    fn add_point_of_interest() {
        assert_eq!(
            order(
                &list()
                    .apply(&AddPointOfInterest {
                        point: point(4, 15.0, false)
                    })
                    .unwrap()
            ),
            [1, 4, 2, 3]
        );
        assert_eq!(
            list().apply(&AddPointOfInterest {
                point: point(2, 1.0, false)
            }),
            Err(PointOfInterestError::PointExists { id: MarkId(2) })
        );
        assert!(matches!(
            list().apply(&AddPointOfInterest {
                point: point(4, f64::NAN, false)
            }),
            Err(PointOfInterestError::NotATime { .. })
        ));
    }

    #[test]
    fn move_point_of_interest() {
        assert_eq!(
            order(&list().apply(&MovePointOfInterest { id: MarkId(1), at: 40.0 }).unwrap()),
            [2, 3, 1]
        );
        assert_eq!(
            list().apply(&MovePointOfInterest { id: MarkId(9), at: 1.0 }),
            Err(PointOfInterestError::NoSuchPoint { id: MarkId(9) })
        );
        assert!(matches!(
            list().apply(&MovePointOfInterest {
                id: MarkId(1),
                at: f64::INFINITY
            }),
            Err(PointOfInterestError::NotATime { .. })
        ));
    }

    #[test]
    fn set_note_and_done() {
        let changed = list()
            .apply(&SetPointOfInterestNote {
                id: MarkId(1),
                note: "kick late".to_string(),
            })
            .and_then(|l| l.apply(&SetPointOfInterestDone { id: MarkId(1), done: true }))
            .unwrap();
        let one = changed.point(MarkId(1)).unwrap();
        assert_eq!((one.note.as_str(), one.done), ("kick late", true));
        assert_eq!(
            list().apply(&SetPointOfInterestDone { id: MarkId(9), done: true }),
            Err(PointOfInterestError::NoSuchPoint { id: MarkId(9) })
        );
        assert_eq!(
            list().apply(&SetPointOfInterestNote {
                id: MarkId(9),
                note: String::new()
            }),
            Err(PointOfInterestError::NoSuchPoint { id: MarkId(9) })
        );
    }

    #[test]
    fn remove_points_of_interest() {
        assert_eq!(
            order(
                &list()
                    .apply(&RemovePointsOfInterest {
                        ids: vec![MarkId(1), MarkId(3)]
                    })
                    .unwrap()
            ),
            [2]
        );
        assert_eq!(
            list().apply(&RemovePointsOfInterest {
                ids: vec![MarkId(1), MarkId(7)]
            }),
            Err(PointOfInterestError::NoSuchPoint { id: MarkId(7) }),
            "all or nothing"
        );
        assert_eq!(order(&list().apply(&RemoveDonePointsOfInterest).unwrap()), [1, 3]);
    }

    #[test]
    fn stepping_goes_past_where_the_cursor_is_and_can_skip_the_done() {
        let points = list();
        let step = |here, forward, open| points.step_from(here, forward, open).map(|point| point.id.0);
        assert_eq!(step(10.0, true, false), Some(2), "the one at the cursor isn't the next");
        assert_eq!(step(10.0, true, true), Some(3), "open skips the done");
        assert_eq!(step(30.002, false, false), Some(2), "within SAME_PLACE is here");
        assert_eq!((step(30.0, true, false), step(10.0, false, false)), (None, None));
    }

    #[test]
    fn as_json() {
        let action: PointOfInterestAction = serde_json::from_str(r#"{"action": "remove_done_points_of_interest"}"#).unwrap();
        assert_eq!(action, RemoveDonePointsOfInterest);
        assert_eq!(
            serde_json::from_value::<PointsOfInterest>(serde_json::to_value(list()).unwrap()).unwrap(),
            list()
        );
        assert!(PointOfInterestError::NoSuchPoint { id: MarkId(4) }.to_string().contains('4'));
        assert!(point_of_interest_action_schema().as_object().is_some());
    }
}
