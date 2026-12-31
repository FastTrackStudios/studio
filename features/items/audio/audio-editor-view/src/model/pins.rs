//! The sound of the items edited together pinned where it is, or dragged
//! into time: the same markers and the same pull as in the arrangement.

use item::{Item, ItemAction};
use item_editing::{pin_at, pin_place, pull, unpinnable};
use slicing_dsp::seams::Mics;

/// Two places nearer than this are one, s.
const SAME: f64 = 1e-6;

/// What plays at `at` on each mic.
fn at<'a>(mics: &'a Mics<'a>, at: f64) -> Vec<&'a Item> {
    mics.iter()
        .filter_map(|items| items.iter().rev().find(|item| item.position <= at && at < item.end()))
        .collect()
}

/// The pin of `mics` nearest `second`, no further off than `near` seconds.
#[must_use]
pub fn near(mics: &Mics, second: f64, near: f64) -> Option<f64> {
    pull::marker_near(&at(mics, second), second, near)
}

/// Every pin of `items`, where it is in the song.
pub fn places(items: &[Item]) -> impl Iterator<Item = f64> + '_ {
    items.iter().flat_map(|item| {
        let inside = move |at: &f64| *at >= item.position && *at <= item.end();
        item.stretch_markers
            .iter()
            .map(move |marker| pin_place(item, marker))
            .filter(inside)
    })
}

/// The sound at `note` pinned on every mic that plays there, nothing moved:
/// on none where one of them can't be.
#[must_use]
pub fn pinned(mics: &Mics, note: f64) -> Vec<ItemAction> {
    let items = at(mics, note);
    if items.iter().any(|item| unpinnable(item).is_some()) {
        return Vec::new();
    }
    items
        .iter()
        .filter_map(|item| {
            Some(ItemAction::AddStretchMarker {
                id: item.id,
                marker: pin_at(item, note)?,
            })
        })
        .collect()
}

/// The sound at `note` taken to `to` on every mic.
#[must_use]
pub fn pulled(mics: &Mics, note: f64, to: f64) -> Vec<ItemAction> {
    pull::pulled(&at(mics, note), note, to)
        .into_iter()
        .flat_map(|(_, actions)| actions)
        .collect()
}

/// The pin at `place` taken out of every mic that has it.
#[must_use]
pub fn taken_out(mics: &Mics, place: f64) -> Vec<ItemAction> {
    at(mics, place)
        .into_iter()
        .filter_map(|item| {
            let index = item
                .stretch_markers
                .iter()
                .position(|marker| (pin_place(item, marker) - place).abs() < SAME)?;
            Some(ItemAction::RemoveStretchMarker {
                id: item.id,
                index: index as u32,
            })
        })
        .collect()
}
