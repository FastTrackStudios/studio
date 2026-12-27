//! An item's rides stay with its sound. Its envelopes (its own volume, pan,
//! mute and pitch, and its takes' volumes) count from its start, so a cut
//! that moves its start moves them, and a second item cut from it gets its
//! own.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

use automation::{AutomationItem, AutomationItemAction, Envelope, EnvelopeId, EnvelopeTime, MOST_RATE, Target};
use comping::LaneId;
use item::{Item, ItemId, Items};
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

    /// The rides of `piece`, cut from `item` (playing its take `take`, of
    /// several): the item's where they were, and the take's volume as the
    /// piece's own where the item has none that plays. Their ids are the
    /// item's, for who adds them to give new ones.
    #[must_use]
    pub fn rides_of_piece(&self, item: &Item, take: Option<LaneId>, piece: &Item) -> Vec<Envelope> {
        let own = |target: &Target| match target {
            Target::ItemVolume(_) => Some(Target::ItemVolume(piece.id)),
            Target::ItemPan(_) => Some(Target::ItemPan(piece.id)),
            Target::ItemMute(_) => Some(Target::ItemMute(piece.id)),
            Target::ItemPitch(_) => Some(Target::ItemPitch(piece.id)),
            _ => None,
        };
        let on: Vec<(Target, &Envelope)> = self
            .rides(item.id)
            .filter_map(|ride| Some((Target::from_address(&ride.target)?, ride)))
            .collect();
        let ridden = |of: Target| on.iter().find(|(target, ride)| *target == of && !ride.bypassed);
        let taken = match (ridden(Target::ItemVolume(item.id)), take) {
            (None, Some(lane)) => ridden(Target::TakeVolume { item: item.id, lane }),
            _ => None,
        };
        let kept = on
            .iter()
            .filter(|(target, _)| taken.is_none() || !matches!(target, Target::ItemVolume(_)))
            .filter_map(|(target, ride)| Some((own(target)?, *ride)))
            .chain(taken.map(|(_, ride)| (Target::ItemVolume(piece.id), *ride)));
        let later = piece.position - item.position;
        kept.map(|(target, ride)| {
            let mut ride = Envelope {
                target: target.address(),
                ..self.as_played(ride)
            };
            for point in &mut ride.points {
                point.at -= later;
            }
            ride
        })
        .collect()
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
        self.rides_put(rides, 1.0, by)
    }

    /// `id` played at another rate, `by` times as long as it was: its rides
    /// are stretched as its sound is.
    pub(crate) fn rides_stretch(&mut self, id: ItemId, by: f64) -> Result<(), ProjectError> {
        if (by - 1.0).abs() < SAME_LENGTH {
            return Ok(());
        }
        let rides: Vec<Envelope> = self.rides(id).cloned().collect();
        self.rides_put(rides, by, 0.0)
    }

    /// The rides of the items a tempo change made longer or shorter than in
    /// `was`, stretched with them. One in beats follows the tempo already.
    pub(crate) fn rides_follow_the_tempo(&mut self, was: &Items) -> Result<(), ProjectError> {
        let ridden = self.automation.envelopes().iter();
        let ridden: BTreeSet<ItemId> = ridden.filter_map(|envelope| item_of(&envelope.target)).collect();
        for id in ridden {
            let (Some(was), Some(now)) = (was.get(id), self.items.get(id)) else {
                continue;
            };
            let by = now.length / was.length;
            if (by - 1.0).abs() < SAME_LENGTH {
                continue;
            }
            let in_seconds = self.rides(id).filter(|ride| ride.time == EnvelopeTime::Seconds);
            let rides: Vec<Envelope> = in_seconds.cloned().collect();
            self.rides_put(rides, by, 0.0)?;
        }
        Ok(())
    }

    /// Each of `rides`, an item's, with what was `at` seconds after the
    /// item's start at `at * scale - by`, and the automation items on it.
    fn rides_put(&mut self, rides: Vec<Envelope>, scale: f64, by: f64) -> Result<(), ProjectError> {
        for ride in rides {
            let in_beats = ride.time == EnvelopeTime::Beats;
            let placed: Vec<AutomationItem> = self.automation_items.on(ride.id).copied().collect();
            let mut now = if in_beats { self.as_played(&ride) } else { ride };
            for point in &mut now.points {
                point.at = point.at * scale - by;
            }
            for item in placed {
                let seconds = |at: f64| if in_beats { self.tempo.seconds_at(Beats(at)).0 } else { at };
                // What played in beats is in the points now.
                if in_beats && !item.muted {
                    let gone = AutomationItemAction::RemoveAutomationItem { id: item.id };
                    self.automation_items = self.automation_items.apply(&self.automation, &gone)?;
                    continue;
                }
                let length = if in_beats {
                    seconds(item.at + item.length) - seconds(item.at)
                } else {
                    item.length
                };
                let at = seconds(item.at) * scale - by;
                self.put_automation_item(&item, at, length * scale, item.rate / scale)?;
            }
            self.automation.replace(now)?;
        }
        Ok(())
    }

    /// `item` from `at` for `length`, playing its curve at `rate`, or as
    /// near to it as one plays.
    fn put_automation_item(&mut self, item: &AutomationItem, at: f64, length: f64, rate: f64) -> Result<(), ProjectError> {
        let AutomationItem { id, offset, .. } = *item;
        let bounds = AutomationItemAction::SetAutomationItemBounds { id, at, length, offset };
        self.automation_items = self.automation_items.apply(&self.automation, &bounds)?;
        let rate = rate.clamp(1.0 / MOST_RATE, MOST_RATE);
        if rate != item.rate {
            let rate = AutomationItemAction::SetAutomationItemRate { id, rate };
            self.automation_items = self.automation_items.apply(&self.automation, &rate)?;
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

const SAME_LENGTH: f64 = 1e-9;

fn item_of(address: &Address) -> Option<ItemId> {
    match address.holder {
        Holder::Item(item) | Holder::Take { item, .. } => Some(ItemId(item)),
        _ => None,
    }
}

impl ProjectState {
    /// Track rides under moving items. Item-local envelopes already
    /// count from the item's start, including effects in an item's chain.
    #[must_use]
    pub fn track_rides(&self, moves: &[automation::follow::ItemMove]) -> Vec<automation::AutomationAction> {
        automation::follow::follow_all(&self.automation, moves, &self.tempo, |address| {
            if let Holder::Slot(block) = address.holder
                && matches!(self.effects.block(block), Some((effect_chains::Owner::Item(_), ..)))
            {
                return None;
            }
            match self.mode_owner(address) {
                Some(automation::ModeOwner::Track(track)) => Some(track.0),
                _ => None,
            }
        })
        .actions
    }
}
