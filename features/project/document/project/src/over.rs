//! "Only here" in a project: a fader's level over some of the song's
//! sections (`automation::Over`), and the rides that go with a section when
//! its edge or all of it is moved.
//!
//! Such a ride names no section: what it is written from are the section's
//! edges, so it is found by them again ([`ProjectState::rides_carried`]).

use alloc::{vec, vec::Vec};

use automation::by_section::{self, SectionFacts, SectionSet};
use automation::{
    Author, Automation, AutomationAction, AutomationError, AutomationItemAction, AutomationItems, BySection, Carried, Envelope, EnvelopeId,
    EnvelopeTime, Held, LEAD, Mode, Over, Part, Parts, Span,
};
use marker::{MarkerAction, Region};
use mixer::{MixerError, StripId};
use parameters::{Address, Holder, strip};

use crate::{ProjectError, ProjectRefusal, ProjectState};

/// Two edges this near are one.
const NEAR: f64 = 1e-3;

/// A strip's gain on top of its fader, whatever its mode: what a section's
/// own level is.
fn trim_of(id: StripId) -> Address {
    let holder = match id {
        StripId::Track(track) => Holder::Track(track.0),
        StripId::Master(_) => Holder::Master,
    };
    Address::new(holder, strip::TRIM_VOLUME)
}

impl ProjectState {
    /// The edit that puts `gain` on top of a strip's fader over `spans` of
    /// the song and leaves the rest of it alone. No gain: as in the rest of
    /// the song again.
    #[must_use]
    pub fn set_fader_over(&self, id: StripId, gain: Option<f64>, spans: &[Span]) -> AutomationAction {
        let value = gain.map(|gain| gain.clamp(0.0, strip::MAX_GAIN));
        let parts = spans.iter().map(|span| Part {
            from: span.from,
            to: span.to,
            value,
        });
        AutomationAction::SetOver {
            rides: vec![Over {
                address: trim_of(id),
                rest: 1.0,
                step: false,
                parts: parts.collect(),
            }],
        }
    }

    /// The gain on top of a strip's fader over `span`, where it has one of
    /// its own there.
    #[must_use]
    pub fn fader_over(&self, id: StripId, span: Span) -> Option<f64> {
        self.parts_on(&trim_of(id))?.over(span)
    }

    /// The parts the ride on `address` was written from, in seconds, when it
    /// is one written part by part and plays.
    #[must_use]
    pub fn parts_on(&self, address: &Address) -> Option<Parts> {
        let ride = self.automation.on(address).filter(|ride| self.plays(ride))?;
        self.parts_of(ride)
    }

    /// The parts `ride` was written from, in seconds, whether or not it
    /// plays.
    #[must_use]
    pub fn parts_of(&self, ride: &Envelope) -> Option<Parts> {
        match ride.time {
            EnvelopeTime::Seconds => ride.parts(),
            EnvelopeTime::Beats => self.counted_in_seconds(ride).parts(),
        }
    }

    fn counted_in_seconds(&self, ride: &Envelope) -> Envelope {
        Envelope {
            points: ride.points_in_seconds(&self.tempo),
            time: EnvelopeTime::Seconds,
            ..ride.clone()
        }
    }

    /// Whether `ride` counts from the song's start: an item's own rides count
    /// from the item.
    fn is_in_the_songs_time(&self, ride: &Envelope) -> bool {
        match ride.target.holder {
            Holder::Item(_) | Holder::Take { .. } => false,
            Holder::Slot(block) => !matches!(self.effects.block(block), Some((effect_chains::Owner::Item(_), ..))),
            _ => true,
        }
    }

    /// The parts of `ride` where it goes with the song's sections: one
    /// written part by part, counted from the song's start.
    #[must_use]
    pub fn sections_ride(&self, ride: &Envelope) -> Option<Parts> {
        if self.is_in_the_songs_time(ride) {
            self.parts_of(ride)
        } else {
            None
        }
    }

    /// What goes with these edits to the song's marks: the rides over the
    /// sections they move, each part with its section, and gone with one that
    /// is removed. `None` when no such ride is there. Whoever moves the song
    /// itself (time cut out or put in) moves its rides too, and doesn't ask.
    #[must_use]
    pub fn rides_carried(&self, moved: &[MarkerAction]) -> Option<AutomationAction> {
        let now = moved
            .iter()
            .try_fold(self.marks.clone(), |marks, action| marks.apply(action))
            .ok()?;
        let carried = |ride: &Envelope| {
            let was = self.sections_ride(ride)?;
            let mut pieces: Vec<(Held, Option<Held>)> = Vec::new();
            for held in &was.held {
                pieces.extend(carried(*held, self.marks.regions(), now.regions()));
            }
            if pieces.iter().all(|(was, now)| *now == Some(*was)) {
                return None;
            }
            // One that is moved onto another is what's heard there.
            pieces.sort_by_key(|(was, now)| *now != Some(*was));
            Some(Carried {
                id: ride.id,
                held: pieces.into_iter().filter_map(|(_, now)| now).collect(),
            })
        };
        let rides: Vec<Carried> = self.automation.envelopes().iter().filter_map(carried).collect();
        (!rides.is_empty()).then_some(AutomationAction::CarryOver { rides })
    }

    /// `rides` where their parts are now, or why not.
    pub(crate) fn carry_over(&self, rides: &[Carried]) -> Result<Automation, ProjectError> {
        let mut automation = self.automation.clone();
        for Carried { id, held } in rides {
            let ride = automation.get(*id).ok_or(AutomationError::NoSuchEnvelope { id: *id })?;
            let parts = self.parts_of(ride).ok_or(AutomationError::RiddenByHand { id: *id })?;
            let ride = self.written(self.counted_in_seconds_if_needed(ride), ride.time, parts.carried(held)?);
            automation.put(ride);
        }
        Ok(automation)
    }

    fn counted_in_seconds_if_needed(&self, ride: &Envelope) -> Envelope {
        match ride.time {
            EnvelopeTime::Seconds => ride.clone(),
            EnvelopeTime::Beats => self.counted_in_seconds(ride),
        }
    }

    /// `ride`, counted in seconds, written from `parts` and counted by `time`.
    fn written(&self, ride: Envelope, time: EnvelopeTime, parts: Parts) -> Envelope {
        let ride = ride.with_parts(parts);
        Envelope {
            points: automation::timebase::convert(&ride.points, EnvelopeTime::Seconds, time, &self.tempo),
            time,
            ..ride
        }
    }

    /// After a tempo edit: a ride over sections is over them still, with the
    /// same short ramps, wherever they are now (`follows`: they kept their
    /// beats, by `place`). Its points on their own beats would miss the edges.
    pub(crate) fn rides_stay_on_their_sections(&mut self, was: &ProjectState, place: impl Fn(f64) -> f64) {
        if was.tempo == self.tempo {
            return;
        }
        for ride in was.automation.envelopes() {
            let Some(parts) = was.sections_ride(ride) else { continue };
            let held: Vec<Held> = parts
                .held
                .iter()
                .map(|held| Held {
                    from: place(held.from),
                    to: place(held.to),
                    ..*held
                })
                .collect();
            let next = if held == parts.held && ride.time == EnvelopeTime::Seconds {
                ride.clone()
            } else {
                self.written(was.counted_in_seconds_if_needed(ride), ride.time, parts.at(&held))
            };
            self.automation.put(next);
        }
    }

    /// `rides` set, or why not: what one is on isn't there, is locked, or
    /// plays no ride.
    pub(crate) fn set_over(&self, rides: &[Over]) -> Result<Automation, ProjectError> {
        rides.iter().try_fold(self.automation.clone(), |automation, over| {
            let address = &over.address;
            self.can_ride(address)?;
            let ride = automation.on(address);
            // One played from pooled pieces was made by hand, too.
            if let Some(ride) = ride.filter(|ride| self.automation_items.on(ride.id).next().is_some()) {
                return Err(AutomationError::RiddenByHand { id: ride.id }.into());
            }
            let on_beats = ride.filter(|ride| ride.time == EnvelopeTime::Beats).map(|ride| ride.id);
            let counted = |automation: Automation, time| match on_beats {
                Some(id) if automation.get(id).is_some() => automation.apply(&AutomationAction::SetEnvelopeTime {
                    id,
                    time,
                    tempo: self.tempo.clone(),
                }),
                _ => Ok(automation),
            };
            let set = AutomationAction::SetOver { rides: vec![over.clone()] };
            let set = counted(automation, EnvelopeTime::Seconds)?.apply(&set)?;
            Ok(counted(set, EnvelopeTime::Beats)?)
        })
    }
}

impl ProjectState {
    /// The song's sections as they stand, in time order, each with its
    /// region's number. How they sound isn't known here.
    #[must_use]
    pub fn sections(&self) -> Vec<(u64, SectionFacts)> {
        let regions = self.marks.regions();
        let on = sections_lane(regions);
        let there = regions
            .iter()
            .filter(|region| region.lane.unwrap_or(0) == on && region.end - region.start > NEAR);
        let mut sections: Vec<(u64, SectionFacts)> = there
            .map(|region| {
                let facts = SectionFacts {
                    name: region.name.clone(),
                    start: region.start,
                    end: region.end,
                    level_db: 0.0,
                    sung: 0.0,
                };
                (region.id.0, facts)
            })
            .collect();
        sections.sort_by(|a, b| a.1.start.total_cmp(&b.1.start));
        sections
    }

    /// `by` over the song's sections: a ride written part by part, as
    /// [`AutomationAction::SetOver`] writes one, or pooled items.
    pub(crate) fn by_section(&self, by: &BySection) -> Result<(Automation, AutomationItems), ProjectError> {
        let plan = by.plan(&self.sections())?;
        if !by.as_items {
            let part = |set: SectionSet| Part {
                from: set.start,
                to: set.end,
                value: (!set.picked_by.is_empty()).then_some(set.value),
            };
            let over = Over {
                address: by.address.clone(),
                rest: by.rest,
                step: false,
                parts: plan.into_iter().map(part).collect(),
            };
            return Ok((self.set_over(&[over])?, self.automation_items.clone()));
        }
        self.can_ride(&by.address)?;
        let was = self.automation.on(&by.address);
        if let Some(ride) = was.filter(|ride| !ride.points.is_empty() || self.automation_items.on(ride.id).next().is_some()) {
            return Err(AutomationError::RiddenByHand { id: ride.id }.into());
        }
        let last = |numbers: &mut dyn Iterator<Item = u64>| numbers.max().unwrap_or(0);
        let mut automation = self.automation.clone();
        let envelope = match was {
            Some(ride) => ride.id,
            None => {
                let new_id = EnvelopeId(last(&mut automation.envelopes().iter().map(|ride| ride.id.0)) + 1);
                let address = by.address.clone();
                automation = automation.apply(&AutomationAction::Automate { address, new_id })?;
                new_id
            }
        };
        let items = &self.automation_items;
        let taken = items
            .pools()
            .iter()
            .map(|pool| pool.id.0)
            .chain(items.items().iter().map(|item| item.id.0));
        let mut next_id = last(&mut { taken });
        let pooled = by_section::pooled(&plan, envelope, by.rest, || {
            next_id += 1;
            next_id
        });
        automation = automation.apply(&AutomationAction::SetEnvelopeTime {
            id: envelope,
            time: EnvelopeTime::Seconds,
            tempo: self.tempo.clone(),
        })?;
        automation = automation.apply(&AutomationAction::WriteAuthored {
            id: envelope,
            author: Author::Sections,
            points: pooled.points,
            keep_user_edits: false,
        })?;
        let mut items = items.clone();
        let pools = pooled.pools.into_iter().map(|pool| AutomationItemAction::AddPool { pool });
        let placed = pooled
            .items
            .into_iter()
            .map(|item| AutomationItemAction::AddAutomationItem { item });
        for action in pools.chain(placed) {
            items = items.apply(&automation, &action)?;
        }
        Ok((automation, items))
    }

    /// Whether a ride written on `address` would be there, may change it
    /// and would be heard.
    fn can_ride(&self, address: &Address) -> Result<(), ProjectError> {
        if !self.has_target(address) {
            return Err(ProjectRefusal::NoSuchTarget { target: address.clone() }.into());
        }
        if self.volume_locked(address) {
            return Err(MixerError::Locked.into());
        }
        if self.mode_for(address) == Mode::Off {
            return Err(ProjectRefusal::AutomationOff.into());
        }
        Ok(())
    }
}

/// The lane the song's sections are on: the one with the most regions.
fn sections_lane(regions: &[Region]) -> u32 {
    let lane = |region: &Region| region.lane.unwrap_or(0);
    let count = |of: u32| regions.iter().filter(|region| lane(region) == of).count();
    let most = regions.iter().map(lane).max_by_key(|of| (count(*of), core::cmp::Reverse(*of)));
    most.unwrap_or(0)
}

/// Whether `region` begins where a part does. One from the song's start
/// begins with it, however little is before the section.
fn begins(region: &Region, at: f64) -> bool {
    (region.start - at).abs() <= NEAR || at == 0.0 && region.start <= LEAD + NEAR
}

/// The regions of `there` that cover `held` one after another, the longest
/// at each place; none when they don't.
fn covering<'a>(held: Held, there: impl Iterator<Item = &'a Region>) -> Vec<&'a Region> {
    let mut inside: Vec<&Region> = there
        .filter(|region| begins(region, held.from) || region.start > held.from)
        .filter(|region| region.end <= held.to + NEAR && region.end - region.start > NEAR)
        .collect();
    inside.sort_by(|a, b| b.start.total_cmp(&a.start).then((b.end - b.start).total_cmp(&(a.end - a.start))));
    // From the last back: what comes after each, up to the part's end.
    let mut reached: Vec<(&Region, Option<usize>)> = Vec::new();
    for region in inside {
        let next = reached.iter().position(|(next, _)| (next.start - region.end).abs() <= NEAR);
        if next.is_some() || (region.end - held.to).abs() <= NEAR {
            reached.push((region, next));
        }
    }
    let mut at = reached.iter().position(|(region, _)| begins(region, held.from));
    let mut covering = Vec::new();
    while let Some((region, next)) = at.map(|at| reached[at]) {
        covering.push(region);
        at = next;
    }
    covering
}

/// `held` as the pieces its sections are, each as it was and as it is where
/// its section is in `now`; `None` for one whose section is gone. A part that
/// is no section's has each edge go with the shortest region that begins, or
/// ends, there.
fn carried(held: Held, was: &[Region], now: &[Region]) -> Vec<(Held, Option<Held>)> {
    let on = sections_lane(was);
    let mut sections = covering(held, was.iter().filter(|region| region.lane.unwrap_or(0) == on));
    if sections.is_empty() {
        sections = covering(held, was.iter());
    }
    if sections.is_empty() {
        return vec![(held, Some(by_edges(held, was, now)))];
    }
    let last = sections.len() - 1;
    let piece = |(n, section): (usize, &&Region)| {
        let piece = Held {
            from: if n == 0 { held.from } else { section.start },
            to: if n == last { held.to } else { section.end },
            ..held
        };
        let there = now.iter().find(|region| region.id == section.id);
        let there = there.map(|there| Held {
            from: if there.start == section.start { piece.from } else { there.start },
            to: if there.end == section.end { piece.to } else { there.end },
            ..piece
        });
        (piece, there)
    };
    sections.iter().enumerate().map(piece).collect()
}

fn by_edges(held: Held, was: &[Region], now: &[Region]) -> Held {
    let goes = |there: &dyn Fn(&Region) -> bool, edge: fn(&Region) -> f64| {
        let section = was
            .iter()
            .filter(|region| there(region))
            .min_by(|a, b| (a.end - a.start).total_cmp(&(b.end - b.start)))?;
        let place = now.iter().find(|region| region.id == section.id).map(edge)?;
        (place != edge(section)).then_some(place)
    };
    let from = goes(&|region| begins(region, held.from), |region| region.start).unwrap_or(held.from);
    let to = goes(&|region| (region.end - held.to).abs() <= NEAR, |region| region.end).unwrap_or(held.to);
    if to > from { Held { from, to, ..held } } else { held }
}
