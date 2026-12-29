//! "Only here" in a project: a fader's level over some of the song's
//! sections (`automation::Over`), and the rides that go with a section when
//! its edge or all of it is moved.
//!
//! Such a ride names no section: what it is written from are the section's
//! edges, so it is found by them again ([`ProjectState::rides_carried`]).

use alloc::{vec, vec::Vec};

use automation::{Automation, AutomationAction, AutomationError, Envelope, EnvelopeTime, Held, LEAD, Mode, Over, Part, Parts, Span};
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
            EnvelopeTime::Beats => Envelope {
                points: ride.points_in_seconds(&self.tempo),
                time: EnvelopeTime::Seconds,
                ..ride.clone()
            }
            .parts(),
        }
    }

    /// What goes with these edits to the song's marks: the rides over the
    /// sections they move, at their edges' new places. `None` when no such
    /// ride is there. Whoever moves the song itself (time cut out or put in)
    /// moves its rides too, and doesn't ask.
    #[must_use]
    pub fn rides_carried(&self, moved: &[MarkerAction]) -> Option<AutomationAction> {
        let now = moved
            .iter()
            .try_fold(self.marks.clone(), |marks, action| marks.apply(action))
            .ok()?;
        let rides: Vec<Over> = self
            .automation
            .envelopes()
            .iter()
            .filter_map(|ride| {
                let was = self.parts_of(ride)?;
                let held: Vec<Held> = was
                    .held
                    .iter()
                    .map(|held| carried(*held, self.marks.regions(), now.regions()))
                    .collect();
                Over::moved(ride.target.clone(), &was, &held)
            })
            .collect();
        (!rides.is_empty()).then_some(AutomationAction::SetOver { rides })
    }

    /// `rides` set, or why not: what one is on isn't there, is locked, or
    /// plays no ride.
    pub(crate) fn set_over(&self, rides: &[Over]) -> Result<Automation, ProjectError> {
        rides.iter().try_fold(self.automation.clone(), |automation, over| {
            let address = &over.address;
            if !self.has_target(address) {
                return Err(ProjectRefusal::NoSuchTarget { target: address.clone() }.into());
            }
            if self.volume_locked(address) {
                return Err(MixerError::Locked.into());
            }
            if self.mode_for(address) == Mode::Off {
                return Err(ProjectRefusal::AutomationOff.into());
            }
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

/// `held` where the sections it is written from are in `now`: each of its
/// edges goes with the shortest region that begins (or ends) there.
fn carried(held: Held, was: &[Region], now: &[Region]) -> Held {
    let goes = |at: f64, edge: fn(&Region) -> f64| {
        // One from the song's start begins with it, however little is before
        // the section.
        let there = |region: &&Region| (edge(region) - at).abs() <= NEAR || at == 0.0 && edge(region) <= LEAD + NEAR;
        let section = was
            .iter()
            .filter(there)
            .min_by(|a, b| (a.end - a.start).total_cmp(&(b.end - b.start)))?;
        let place = now.iter().find(|region| region.id == section.id).map(edge)?;
        (place != edge(section)).then_some(place)
    };
    let from = goes(held.from, |region| region.start).unwrap_or(held.from);
    let to = goes(held.to, |region| region.end).unwrap_or(held.to);
    if to > from { Held { from, to, ..held } } else { held }
}
