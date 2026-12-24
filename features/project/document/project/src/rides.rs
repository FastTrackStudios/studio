//! An item's rides stay with its sound. Its envelopes (its own volume, pan,
//! mute and pitch, and its takes' volumes) count from its start, so a cut
//! that moves its start moves them, and a second item cut from it gets its
//! own.

use alloc::{collections::BTreeMap, vec::Vec};

use automation::{AutomationItem, AutomationItemAction, Envelope, EnvelopeId, EnvelopeTime};
use item::ItemId;
use parameters::{Address, Holder};
use time::Beats;

use crate::{ProjectError, ProjectState};

/// `address` on item `to` instead of `from`, if it is one of `from`'s.
fn moved(address: &Address, from: ItemId, to: ItemId) -> Option<Address> {
    let holder = match address.holder {
        Holder::Item(item) if item == from.0 => Holder::Item(to.0),
        Holder::Take { item, lane } if item == from.0 => Holder::Take { item: to.0, lane },
        _ => return None,
    };
    Some(Address {
        holder,
        parameter: address.parameter.clone(),
    })
}

impl ProjectState {
    /// The envelopes of `id`.
    fn rides(&self, id: ItemId) -> impl Iterator<Item = &Envelope> {
        self.automation
            .envelopes()
            .iter()
            .filter(move |envelope| moved(&envelope.target, id, id).is_some())
    }

    /// `envelope` as it plays, in seconds, with its automation items in it.
    fn as_played(&self, envelope: &Envelope) -> Envelope {
        let mut points = automation::flatten_in_seconds(envelope, &self.automation_items, &self.tempo);
        // A looped curve with points past its end comes out of order.
        points.sort_by(|a, b| a.at.total_cmp(&b.at));
        // The same points at other times keep who they are, and who made them.
        let same = self.automation_items.on(envelope.id).all(|item| item.muted);
        let (point_ids, authors) = if same {
            (envelope.point_ids.clone(), envelope.authors.clone())
        } else {
            (Vec::new(), BTreeMap::new())
        };
        Envelope {
            points,
            point_ids,
            authors,
            time: EnvelopeTime::Seconds,
            ..envelope.clone()
        }
    }

    /// `id`'s start moved `by` seconds later, its sound where it was: its
    /// rides start as much earlier. A point left before the start is kept:
    /// it is there again when the start is pulled back out. One in beats
    /// counts seconds from then on: beats have no place before the first.
    pub(crate) fn rides_stay(&mut self, id: ItemId, by: f64) -> Result<(), ProjectError> {
        if by == 0.0 {
            return Ok(());
        }
        let rides: Vec<Envelope> = self.rides(id).cloned().collect();
        for ride in rides {
            let in_beats = ride.time == EnvelopeTime::Beats;
            let placed: Vec<AutomationItem> = self.automation_items.on(ride.id).copied().collect();
            let mut now = if in_beats { self.as_played(&ride) } else { ride };
            for point in &mut now.points {
                point.at -= by;
            }
            for item in placed {
                let seconds = |at: f64| if in_beats { self.tempo.seconds_at(Beats(at)).0 } else { at };
                // What played in beats is in the points now.
                let action = if in_beats && !item.muted {
                    AutomationItemAction::RemoveAutomationItem { id: item.id }
                } else {
                    AutomationItemAction::SetAutomationItemBounds {
                        id: item.id,
                        at: seconds(item.at) - by,
                        length: seconds(item.at + item.length) - seconds(item.at),
                        offset: item.offset,
                    }
                };
                self.automation_items = self.automation_items.apply(&self.automation, &action)?;
            }
            self.automation.replace(now)?;
        }
        Ok(())
    }

    /// `to`, cut from `from`, `starts` seconds after its start, playing on:
    /// it gets the rides of `from` from there.
    pub(crate) fn rides_go_on(&mut self, from: ItemId, to: ItemId, starts: f64) -> Result<(), ProjectError> {
        let copies: Vec<Envelope> = self
            .rides(from)
            .filter_map(|envelope| {
                Some(Envelope {
                    target: moved(&envelope.target, from, to)?,
                    ..self.as_played(envelope)
                })
            })
            .collect();
        // In the order of their ids.
        let next = self.automation.envelopes().last().map_or(0, |envelope| envelope.id.0) + 1;
        for (id, mut envelope) in (next..).zip(copies) {
            envelope.id = EnvelopeId(id);
            for point in &mut envelope.points {
                point.at -= starts;
            }
            self.automation.add(envelope)?;
        }
        Ok(())
    }
}
