//! Who is working on what: what a person says is theirs for now, and what
//! follows from what their screen already says (an item in their editor, a
//! drag). Presence: live, never saved, gone with whoever holds it.
//!
//! - **Soft** ([`Strength::Soft`]) is shown. Everyone's edits go on, and two
//!   people's work merges as `features/session/sync/CONFLICTS.md` says.
//! - **Hard** ([`Strength::Hard`]) is one at a time: nobody else changes what
//!   it covers, and it can't be taken while somebody else works inside it.
//! - A **held control** is neither: it's in [`Presence::mixer`](crate::Presence)
//!   while a finger is on it, and moves for nobody else ([`Session::holder_of`]).
//!
//! Nobody needs a claim to edit. Alone, or with the line down, every claim is
//! one's own, and the merge settles what two people did apart.

use item::ItemId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::{Author, Device, Open, Permission, PersonId, PersonKind, Presence, Session, SessionError, in_midi::InMidi};

/// The most one device claims at once.
pub const MOST_CLAIMS: usize = 8;

/// What a screen shows someone working on is theirs for this long after they
/// last did anything: an editor left open doesn't keep others out for ever.
pub const WORKING_FOR_MS: f64 = 120_000.0;

/// What can be claimed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    /// An item, with its notes, takes and clips.
    Item { item: ItemId },
    /// An effect or an instrument, by its block's id.
    Effect { block: u64 },
    /// A track: its items, effects, envelopes and strip.
    Track { track: TrackId },
    /// The tempo map and the time signatures.
    Tempo,
    /// The song's key.
    Key,
    /// Everything in the song.
    Session,
}

impl Target {
    /// Whether `other` is this, or a part of it. `track_of`: the track an
    /// item or an effect is on.
    #[must_use]
    pub fn covers(self, other: Target, track_of: &dyn Fn(Target) -> Option<TrackId>) -> bool {
        match self {
            Target::Session => true,
            Target::Track { track } => self == other || track_of(other) == Some(track),
            Target::Item { .. } | Target::Effect { .. } | Target::Tempo | Target::Key => self == other,
        }
    }
}

/// How much a claim asks of everyone else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Strength {
    /// Shown: the others' edits go on.
    Soft,
    /// One at a time: the others' edits to it are refused.
    Hard,
}

/// Something one person is working on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Claim {
    pub what: Target,
    pub strength: Strength,
    /// When it was taken, by the clock of whoever took it: the same number on
    /// every copy, so of two taken at once all of them let the same one stand.
    pub since_ms: f64,
}

impl Presence {
    /// What this screen shows its person working on, without their having
    /// claimed it.
    fn working_on(&self) -> impl Iterator<Item = Target> + '_ {
        let open = self.open.iter().map(|open| match *open {
            Open::Effect { block } => Target::Effect { block },
            Open::Clip { item, .. } => Target::Item { item },
        });
        let notes = self.midi.item.into_iter().chain(self.midi.more.keys().copied());
        let (dragged, tracks): (Option<Target>, &[TrackId]) = match &self.gesture {
            Some(timeline::Gesture::Item { item, .. }) => (Some(Target::Item { item: *item }), &[]),
            Some(timeline::Gesture::Swipe { track, .. }) => (Some(Target::Track { track: *track }), &[]),
            Some(timeline::Gesture::Tracks { tracks, .. }) => (None, tracks),
            Some(
                timeline::Gesture::Marquee { .. }
                | timeline::Gesture::Razor { .. }
                | timeline::Gesture::Time { .. }
                | timeline::Gesture::MoveRazor { .. },
            )
            | None => (None, &[]),
        };
        open.chain(notes.map(|item| Target::Item { item }))
            .chain(dragged)
            .chain(tracks.iter().map(|&track| Target::Track { track }))
    }

    /// Whether this says its person is working on `what`, claimed or not.
    fn says(&self, what: Target) -> bool {
        self.claims.iter().any(|claim| claim.what == what) || self.working_on().any(|one| one == what)
    }

    /// Whether anything but the playhead differs: whoever listens does nothing.
    pub(crate) fn is_doing_as(&self, before: &Presence) -> bool {
        // Taken apart whole: a field added later has to say which it is.
        let Presence {
            mixer,
            timeline,
            pointer,
            playhead: _,
            gesture,
            midi,
            chart,
            // It moves by itself for whoever follows.
            looking: _,
            in_midi,
            open,
            // Given to them, not something they do.
            seat: _,
            claims,
        } = self;
        // What their roll shows moves by itself too.
        let in_notes = |midi: &Option<InMidi>| {
            midi.as_ref().map(
                |InMidi {
                     item,
                     tool,
                     pitch,
                     looks: _,
                     drafts,
                 }| (*item, tool.clone(), *pitch, drafts.clone()),
            )
        };
        (mixer, timeline, pointer, gesture) == (&before.mixer, &before.timeline, &before.pointer, &before.gesture)
            && (midi, chart, open, claims) == (&before.midi, &before.chart, &before.open, &before.claims)
            && in_notes(in_midi) == in_notes(&before.in_midi)
    }
}

impl Device {
    /// What its person is working on here, the claimed first. What only the
    /// screen says counts while they're at it ([`WORKING_FOR_MS`]).
    pub fn claims(&self) -> impl Iterator<Item = Claim> + '_ {
        let at_it = self.heard_ms - self.did_ms <= WORKING_FOR_MS;
        let shown = self.presence.working_on().filter(move |_| at_it).map(|what| Claim {
            what,
            strength: Strength::Soft,
            since_ms: self.did_ms,
        });
        self.presence
            .claims
            .iter()
            .copied()
            .chain(shown)
            .filter(|claim| !self.broken.iter().any(|broken| *broken == claim.what))
    }

    /// Take in what the device says now.
    pub(crate) fn hears(&mut self, presence: &Presence, at_ms: f64) {
        if !presence.is_doing_as(&self.presence) {
            self.did_ms = at_ms;
        }
        // Said no more, it may be claimed again.
        self.broken.retain(|broken| presence.says(*broken));
        self.presence = presence.clone();
        self.heard_ms = at_ms;
    }
}

impl Session {
    /// Who else works on `what`, or on something in it, so that `by` can't do
    /// something as strong as `strength` to it: the person, and what's theirs.
    #[must_use]
    pub fn in_the_way(
        &self,
        by: Author,
        what: Target,
        strength: Strength,
        track_of: &dyn Fn(Target) -> Option<TrackId>,
    ) -> Option<(PersonId, Claim)> {
        // Of two hard claims taken at once, every copy lets the same stand.
        let ours = self
            .devices_of(by.person)
            .flat_map(Device::claims)
            .filter(|claim| claim.strength == Strength::Hard && claim.what.covers(what, track_of))
            .map(|claim| claim.since_ms)
            .min_by(f64::total_cmp);
        let others = self.devices.iter().filter(|device| device.author.person != by.person);
        others
            .flat_map(|device| device.claims().map(|claim| (device.author.person, claim)))
            .find(|(person, claim)| {
                let hard = claim.strength == Strength::Hard;
                let is_meant = hard && claim.what.covers(what, track_of) || strength == Strength::Hard && what.covers(claim.what, track_of);
                let is_ours = hard && ours.is_some_and(|since| (since, by.person) < (claim.since_ms, *person));
                is_meant && !is_ours
            })
    }

    /// Whose hand is on the control at `address`, when it isn't `by`'s to
    /// move. Two who took it at once: it's the lower one's.
    #[must_use]
    pub fn holder_of(&self, by: Author, address: &parameters::Address) -> Option<PersonId> {
        let holds = |device: &&Device| device.presence.mixer.iter().any(|hand| hand.address == *address);
        let first = self.devices.iter().filter(holds).map(|device| device.author.person).min()?;
        (first != by.person).then_some(first)
    }

    /// The claims of `person`, on any device.
    pub fn claims_of(&self, person: PersonId) -> impl Iterator<Item = Claim> + '_ {
        self.devices_of(person).flat_map(Device::claims)
    }

    pub(crate) fn claim(&mut self, by: Author, claim: Claim) -> Result<(), SessionError> {
        crate::check_time(claim.since_ms)?;
        self.check(by, Permission::Edit)?;
        // What's on which track is the song's, which this doesn't hold:
        // whoever edits asks again with it.
        if let Some((by, theirs)) = self.in_the_way(by, claim.what, claim.strength, &|_| None) {
            return Err(SessionError::Claimed { by, what: theirs.what });
        }
        let device = self
            .devices
            .iter_mut()
            .find(|device| device.author == by)
            .ok_or(SessionError::NotHere { author: by })?;
        let claims = &mut device.presence.claims;
        if let Some(one) = claims.iter_mut().find(|one| one.what == claim.what) {
            one.strength = claim.strength;
        } else if claims.len() >= MOST_CLAIMS {
            return Err(SessionError::TooManyClaims);
        } else {
            claims.push(claim);
        }
        device.broken.retain(|broken| *broken != claim.what);
        Ok(())
    }

    pub(crate) fn release(&mut self, by: Author, what: Target) -> Result<(), SessionError> {
        let device = self
            .devices
            .iter_mut()
            .find(|device| device.author == by)
            .ok_or(SessionError::NotHere { author: by })?;
        let before = device.presence.claims.len();
        device.presence.claims.retain(|claim| claim.what != what);
        if device.presence.claims.len() == before {
            return Err(SessionError::NotClaimed { person: by.person, what });
        }
        Ok(())
    }

    /// The leader ends anyone's claim, without a leader any member does, and
    /// a person always their own agent's.
    pub(crate) fn break_claim(&mut self, by: Author, person: PersonId, what: Target) -> Result<(), SessionError> {
        let theirs = self.person(person).ok_or(SessionError::NoSuchPerson { person })?;
        let is_my_agents = theirs.kind == PersonKind::Agent { person: by.person };
        if !is_my_agents {
            self.check(by, Permission::Edit)?;
            if self.leader().is_some_and(|leader| leader != by.person) {
                return Err(SessionError::NotAllowed {
                    person: by.person,
                    what: Permission::SetRoles,
                });
            }
        }
        let mut found = false;
        for device in self.devices.iter_mut().filter(|device| device.author.person == person) {
            if device.claims().any(|claim| claim.what == what) {
                device.broken.push(what);
                found = true;
            }
        }
        if found {
            Ok(())
        } else {
            Err(SessionError::NotClaimed { person, what })
        }
    }
}

pub(crate) fn check(claims: &[Claim]) -> Result<(), SessionError> {
    if claims.len() > MOST_CLAIMS {
        return Err(SessionError::TooManyClaims);
    }
    claims.iter().try_for_each(|claim| crate::check_time(claim.since_ms))
}
