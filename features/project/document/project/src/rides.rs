//! An item's rides stay with its sound. Its envelopes (its own volume, pan,
//! mute and pitch, and its takes' volumes) count from its start, so a cut
//! that moves its start moves them, another rate stretches them, and a
//! second item cut from it gets its own. So does a copy, with the lanes and comps of its takes
//! ([`ItemsOwn`]).

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

use automation::{AutomationAction, AutomationItem, AutomationItemAction, Envelope, EnvelopeId, EnvelopeTime, MOST_RATE, Target};
use comping::{Comping, CompingAction, LaneId};
use item::{Item, ItemId, Items};
use parameters::{Address, Holder};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::Beats;

use crate::{
    InBeats, ProjectAction, ProjectError, ProjectState,
    lanes::{self, Owner},
};

/// Lengths whose ratio is this near 1 are the same.
const SAME_LENGTH: f64 = 1e-9;

/// What decides which of an item's takes plays and how loud, that the item
/// itself doesn't hold: what a copy of it is given, as a split's second half
/// is. Not all there is outside it: effects of its own stay with it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemsOwn {
    /// Its takes' lanes and comps, in seconds of its content.
    #[serde(default, skip_serializing_if = "Comping::is_empty")]
    pub comping: Comping,
    /// Its envelopes, in seconds from its start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rides: Vec<Envelope>,
}

impl ItemsOwn {
    /// The same for `item` put at `position`, where a beat may be longer:
    /// its takes' areas stay on what they played.
    #[must_use]
    pub fn moved(mut self, song: InBeats<'_>, item: &Item, position: f64) -> ItemsOwn {
        let scale = song.scale(item, position);
        if scale != 1.0 {
            self.comping = self.comping.retimed(|_, at| at * scale);
        }
        self
    }
}

/// The item whose parameter `address` is, or one of whose takes' it is.
fn item_of(address: &Address) -> Option<ItemId> {
    match address.holder {
        Holder::Item(item) | Holder::Take { item, .. } => Some(ItemId(item)),
        _ => None,
    }
}

/// `ride`, an item's, as item `to`'s; none if it isn't an item's.
fn given(ride: &Envelope, to: ItemId) -> Option<Envelope> {
    let holder = match ride.target.holder {
        Holder::Item(_) => Holder::Item(to.0),
        Holder::Take { lane, .. } => Holder::Take { item: to.0, lane },
        _ => return None,
    };
    Some(Envelope {
        target: Address {
            holder,
            parameter: ride.target.parameter.clone(),
        },
        ..ride.clone()
    })
}

impl ProjectState {
    /// The envelopes of `id`.
    fn rides(&self, id: ItemId) -> impl Iterator<Item = &Envelope> {
        self.automation
            .envelopes()
            .iter()
            .filter(move |envelope| item_of(&envelope.target) == Some(id))
    }

    /// The envelopes of `id` from `starts` seconds after its start, as they
    /// play.
    fn rides_from(&self, id: ItemId, starts: f64) -> Vec<Envelope> {
        self.rides(id)
            .map(|envelope| {
                let mut ride = self.as_played(envelope);
                for point in &mut ride.points {
                    point.at -= starts;
                }
                ride
            })
            .collect()
    }

    /// `rides` as `to`'s, under the ids after the last envelope's (they are
    /// in the order of their ids).
    fn rides_of<'a>(&self, rides: impl IntoIterator<Item = (&'a Envelope, ItemId)>) -> Vec<Envelope> {
        let next = self.automation.envelopes().last().map_or(0, |envelope| envelope.id.0) + 1;
        let rides = rides.into_iter().filter_map(|(ride, to)| given(ride, to));
        (next..)
            .zip(rides)
            .map(|(id, ride)| Envelope {
                id: EnvelopeId(id),
                ..ride
            })
            .collect()
    }

    /// What `part` has of its own: an item that is here or, by the same id,
    /// a stretch cut from it, which has what is under it, as a split's
    /// second half does.
    #[must_use]
    pub fn own_of(&self, part: &Item) -> ItemsOwn {
        let Some(whole) = self.items.get(part.id) else {
            return ItemsOwn::default();
        };
        let by = self.in_beats().recounted_by(whole, part);
        let comping = self.comping(Owner::Item(whole.id));
        ItemsOwn {
            comping: if by == 0.0 { comping } else { comping.retimed(|_, at| at + by) },
            rides: self.rides_from(whole.id, part.position - whole.position),
        }
    }

    /// The actions that give items just added what each has of its own.
    #[must_use]
    pub fn giving(&self, items: &[(ItemId, &ItemsOwn)]) -> Vec<ProjectAction> {
        let takes = items.iter().flat_map(|(id, own)| {
            let made = lanes::building_actions(Owner::Item(*id), &own.comping).into_iter();
            // An audition is nobody's edit.
            made.filter(|made| !matches!(made.action, CompingAction::AuditionLane { .. }))
                .map(ProjectAction::from)
        });
        let rides = items.iter().flat_map(|(id, own)| own.rides.iter().map(move |ride| (ride, *id)));
        let rides = self.rides_of(rides).into_iter();
        takes
            .chain(rides.map(|envelope| AutomationAction::AddEnvelope { envelope }.into()))
            .collect()
    }

    /// [`ProjectState::giving`] one item, on this project.
    pub(crate) fn give(&mut self, to: ItemId, own: ItemsOwn) -> Result<(), ProjectError> {
        for envelope in self.rides_of(own.rides.iter().map(|ride| (ride, to))) {
            self.automation.add(envelope)?;
        }
        self.compings.set(Owner::Item(to), own.comping);
        Ok(())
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
        let rides = self.rides_from(from, starts);
        for envelope in self.rides_of(rides.iter().map(|ride| (ride, to))) {
            self.automation.add(envelope)?;
        }
        Ok(())
    }
}
