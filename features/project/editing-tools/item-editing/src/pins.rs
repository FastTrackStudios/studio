//! Stretch markers set and taken out by hand: where the sound of an item is
//! pinned, on every item edited with it alike, so mics stay together.

use audio_item::warp::Warp;
use item::{Item, ItemAction, StretchMarker};
use project::ProjectState;

use crate::{ArrangeError, Edited, On, SHORTEST, plan::is_audio, reached};

/// Two places nearer than this are one (seconds).
const SAME: f64 = 1e-6;

/// Where `marker` of `item` is on the timeline.
#[must_use]
pub fn pin_place(item: &Item, marker: &StretchMarker) -> f64 {
    let into = marker.position / item.rate;
    if item.reversed { item.end() - into } else { item.position + into }
}

/// The marker of `item` that pins the sound heard at `at` where it is: none
/// where it has one, or outside it.
#[must_use]
pub fn pin_at(item: &Item, at: f64) -> Option<StretchMarker> {
    let inside = at >= item.position && at <= item.end();
    let new = |marker: &StretchMarker| (pin_place(item, marker) - at).abs() >= SHORTEST;
    (inside && item.stretch_markers.iter().all(new)).then(|| {
        let into = if item.reversed { item.end() - at } else { at - item.position };
        StretchMarker::new(into * item.rate, Warp::of(item).at(at - item.position))
    })
}

/// Why the sound of `item` can't be pinned.
#[must_use]
pub fn unpinnable(item: &Item) -> Option<&'static str> {
    if !is_audio(item) {
        Some("only a recording is stretched")
    } else if item.takes.iter().any(|take| take.offset != item.offset) {
        Some("its takes start at other places in their recordings")
    } else if item.stretch_markers.iter().any(|marker| marker.slope != 0.0) {
        Some("its speed changes between two of its stretch markers")
    } else {
        None
    }
}

pub(crate) fn pin(project: &ProjectState, to: &mut Edited, on: &On, at: &[f64]) -> Result<(), ArrangeError> {
    for item in reached(project, on)? {
        if let Some(why) = unpinnable(&item) {
            to.leave(item.id, why);
            continue;
        }
        for at in at {
            let now = to.item(item.id).unwrap_or_else(|| item.clone());
            if let Some(marker) = pin_at(&now, *at) {
                to.make(ItemAction::AddStretchMarker { id: item.id, marker })?;
            }
        }
    }
    if to.actions.is_empty() {
        let why = to
            .report
            .left
            .first()
            .map_or("there's no sound there to pin", |left| left.why.as_str());
        return Err(ArrangeError::NothingToDo { why: why.into() });
    }
    Ok(())
}

pub(crate) fn unpin(project: &ProjectState, to: &mut Edited, on: &On, at: Option<f64>) -> Result<(), ArrangeError> {
    let items = reached(project, on)?;
    let places = items
        .iter()
        .flat_map(|item| item.stretch_markers.iter().map(move |marker| pin_place(item, marker)));
    // The one place nearest, on each that has it.
    let only = at.and_then(|at| places.min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs())));
    for item in &items {
        for (index, marker) in item.stretch_markers.iter().enumerate().rev() {
            if only.is_none_or(|only| (pin_place(item, marker) - only).abs() < SAME) {
                to.make(ItemAction::RemoveStretchMarker {
                    id: item.id,
                    index: index as u32,
                })?;
            }
        }
    }
    if to.actions.is_empty() {
        return Err(ArrangeError::NothingToDo {
            why: "there are no stretch markers there".into(),
        });
    }
    Ok(())
}
