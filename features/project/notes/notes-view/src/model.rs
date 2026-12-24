//! What the notes panel shows and what each gesture asks for: pure.

use marker::{MarkId, PointOfInterest, PointOfInterestAction, PointsOfInterest};

/// One note as the panel lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: MarkId,
    /// Seconds from the start, and as the panel says it (`m:ss.t`).
    pub at: f64,
    pub time: String,
    pub note: String,
    pub done: bool,
}

/// The notes in time order, the open ones counted.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shown {
    pub rows: Vec<Row>,
    pub open: usize,
}

/// `points` as the panel lists them.
#[must_use]
pub fn shown(points: &PointsOfInterest) -> Shown {
    let rows: Vec<Row> = points
        .points()
        .iter()
        .map(|point| Row {
            id: point.id,
            at: point.at,
            time: time(point.at),
            note: point.note.clone(),
            done: point.done,
        })
        .collect();
    let open = rows.iter().filter(|row| !row.done).count();
    Shown { rows, open }
}

/// `seconds` as `m:ss.t` (a tenth): what a note's time reads as.
#[must_use]
pub fn time(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    format!("{}:{:02}.{}", tenths / 600, (tenths / 10) % 60, tenths % 10)
}

/// A new note at `at` seconds (the playhead), empty, with an id past
/// every mark's (`taken`: ids already used anywhere in the song's marks).
#[must_use]
pub fn add(at: f64, taken: impl IntoIterator<Item = MarkId>) -> PointOfInterestAction {
    let id = MarkId(taken.into_iter().map(|id| id.0 + 1).max().unwrap_or(1));
    PointOfInterestAction::AddPointOfInterest {
        point: PointOfInterest {
            id,
            at: at.max(0.0),
            note: String::new(),
            done: false,
        },
    }
}

/// A note's text as typed: nothing when it didn't change.
#[must_use]
pub fn typed(row: &Row, text: &str) -> Option<PointOfInterestAction> {
    (row.note != text).then(|| PointOfInterestAction::SetPointOfInterestNote {
        id: row.id,
        note: text.to_owned(),
    })
}

/// A note's tick pressed: done, or open again.
#[must_use]
pub fn ticked(row: &Row) -> PointOfInterestAction {
    PointOfInterestAction::SetPointOfInterestDone {
        id: row.id,
        done: !row.done,
    }
}

/// A note taken off.
#[must_use]
pub fn removed(row: &Row) -> PointOfInterestAction {
    PointOfInterestAction::RemovePointsOfInterest { ids: vec![row.id] }
}

/// The done notes cleared: nothing when none is done.
#[must_use]
pub fn cleared(shown: &Shown) -> Option<PointOfInterestAction> {
    shown
        .rows
        .iter()
        .any(|row| row.done)
        .then_some(PointOfInterestAction::RemoveDonePointsOfInterest)
}
