//! Copies of items for what's played and never kept: a clip going round, an
//! item cut where a clip comes in.

use alloc::vec::Vec;

use automation::{Envelope, EnvelopeId, EnvelopeTime};
use curve::Point;
use item::{Item, ItemAction, ItemId};
use note_map::{MapOwner, NoteMaps};
use parameters::{Address, Holder};

use crate::{ProjectState, lanes::Owner};

/// Whose `holder` is, when it's an item's or one of its takes'.
const fn item_of(holder: Holder) -> Option<ItemId> {
    match holder {
        Holder::Item(id) | Holder::Take { item: id, .. } => Some(ItemId(id)),
        _ => None,
    }
}

/// `envelope` of `was` as `copy`'s, whose start can be further in.
fn envelope_of(envelope: &Envelope, was: &Item, copy: &Item, id: EnvelopeId) -> Envelope {
    let holder = match envelope.target.holder {
        Holder::Take { lane, .. } => Holder::Take { item: copy.id.0, lane },
        _ => Holder::Item(copy.id.0),
    };
    let mut made = Envelope {
        id,
        target: Address {
            holder,
            parameter: envelope.target.parameter.clone(),
        },
        ..envelope.clone()
    };
    if made.time == EnvelopeTime::default() {
        let into = (copy.offset - was.offset) / was.rate;
        let count = |at: f64| (at - into) * was.rate / copy.rate;
        // The last point before the copy's start holds from there.
        let passed = made.points.partition_point(|point| count(point.at) <= 0.0).saturating_sub(1);
        made.points.drain(..passed);
        made.point_ids.drain(..passed.min(made.point_ids.len()));
        for point in &mut made.points {
            *point = Point {
                at: count(point.at).max(0.0),
                ..*point
            };
        }
    }
    made
}

impl ProjectState {
    /// With each of `copies` beside the items there, played as the item it's
    /// `of` is: through its takes, its named notes and its envelopes. Each has an id
    /// of its own. One that can't be on the timeline is left out.
    pub fn add_copies(&mut self, copies: impl IntoIterator<Item = (ItemId, Item)>) {
        let mut maps = Vec::new();
        let mut next = self
            .automation
            .envelopes()
            .iter()
            .map(|envelope| envelope.id.0)
            .max()
            .unwrap_or_default();
        for (of, copy) in copies {
            let Some(was) = self.items.get(of).cloned() else { continue };
            let id = copy.id;
            if self.items.apply_in_place(&ItemAction::AddItem { item: copy.clone() }).is_err() {
                continue;
            }
            if let Some(comping) = self.compings.get(Owner::Item(of)).cloned() {
                self.compings.set(Owner::Item(id), comping);
            }
            maps.extend(self.note_maps.get(MapOwner::Item(of)).map(|map| (MapOwner::Item(id), map.clone())));
            let theirs = self
                .automation
                .envelopes()
                .iter()
                .filter(|envelope| item_of(envelope.target.holder) == Some(of));
            let made: Vec<Envelope> = theirs
                .map(|envelope| {
                    next += 1;
                    envelope_of(envelope, &was, &copy, EnvelopeId(next))
                })
                .collect();
            made.into_iter().for_each(|envelope| self.automation.put(envelope));
        }
        if !maps.is_empty() {
            let all = self.note_maps.all().map(|(owner, map)| (owner, map.clone()));
            self.note_maps = NoteMaps::from_maps(all.chain(maps));
        }
    }
}
