//! Who is here: the people in a session, the devices each is on, what each
//! is doing right now, who follows whom, and what each may do.
//!
//! - [`Author`]: who an edit is by, a person on a device. **The document's
//!   undo is per author** (see below).
//! - [`Person`] and [`Device`]: stable ids, a name, a role ([`Role`]), and
//!   for each device its [`Presence`], in the document's units.
//! - [`SessionAction`]: everything anyone can do to the session, and
//!   [`Session::apply`]: what each does and when it's refused, given who
//!   asks.
//! - [`claims`]: who is working on what, so that two people don't change one
//!   thing that only one can.
//! - [`SessionHost`]: the service a device offers its session through: who
//!   is here, this device's sync lock (`sync`'s `Hold`) and its connection
//!   (`carrier`'s `Connection`), each by its own actions and rules.
//!
//! Everything here is Presence or Room state (the guide's `state/kinds.md`):
//! sent live, **never saved**, never undone, gone when the person goes. A
//! [`Session`] has no file format and nothing here names one.
//!
//! **Roles** are old Studio's room's (`room`, `6985ad98f`): a room has at
//! most one **leader**, who loads what everyone opens and drives the
//! transport everyone follows; **members** edit the document together; a
//! **guest** follows and edits nothing. Without a leader (a set shared
//! with `SESSION_TOGETHER_SHARE`), everyone who joined is a member. An
//! agent editing through a person's MCP is listed as a person of its own
//! (old `ROOM`'s `agents`), with its person's role. [`Session::allows`] is
//! the one rule the document and the transport ask before running anyone's
//! action.
//!
//! **Who undo belongs to.** Undo takes back *your own* last step and
//! leaves everyone else's (the guide's `state/undo.md`). "You" is an
//! [`Author`]: a person on one device. A document keeps one history per
//! author (a CRDT document gives each its own peer: [`Author::peer`]), so
//! Carter's undo on the phone never takes back what Carter did on the
//! laptop a minute ago, and an agent's steps are its own, apart from the
//! person it works for (old `AGENT_RUN`). Every action reaches the
//! document with its author (`actions::Request`'s `by`); an HTTP or MCP
//! client that names none acts as [`Author::LOCAL`], so today every such
//! client shares one history, as they did before.
//!
//! The shapes follow daw-lite's session (`apps/session`: presence in the
//! document's units, a timeout for the quiet) and old Studio's live-doc
//! presence (a playhead stamped with the time it was true).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod chart_presence;
pub mod claims;
pub mod follow;
pub mod in_midi;
pub mod pace;

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

/// A device that hasn't been heard from for this long has gone (daw-lite's
/// `PRESENCE_TIMEOUT_MS`): every device sends its presence now and then
/// even when nothing changed.
pub const PRESENCE_TIMEOUT_MS: f64 = 6_000.0;

/// A person, the same on every device and every time they come back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PersonId(pub u64);

/// A device: a desktop app, a browser tab, a phone, an engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct DeviceId(pub u64);

/// Who an edit is by: a person on one device. The document keys its undo
/// history on this, so each author undoes their own steps only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Author {
    pub person: PersonId,
    pub device: DeviceId,
}

impl Author {
    /// Whoever acts on this device without naming themselves: the command
    /// line, an HTTP or MCP client that sends no `by`. They share one
    /// undo history.
    pub const LOCAL: Author = Author {
        person: PersonId(0),
        device: DeviceId(0),
    };

    /// The number a CRDT document uses for this author's changes: the
    /// same for the same author everywhere, and different for different
    /// authors (two that differ only in person or only in device differ
    /// here). A splitmix of both.
    pub const fn peer(&self) -> u64 {
        let mut x = self.person.0.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ self.device.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^ (x >> 31)
    }
}

/// What a person may do in a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Loads what everyone opens, drives the transport everyone follows,
    /// hands out roles. At most one.
    Leader,
    /// Edits the document with everyone else.
    Member,
    /// Follows; edits nothing.
    Guest,
}

/// Something only some roles may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// Change the document: any project action, undo and redo.
    Edit,
    /// Choose what everyone has open.
    Load,
    /// Play, stop and move the transport everyone hears, and choose
    /// whether everyone plays together.
    Transport,
    /// Give someone another role.
    SetRoles,
}

impl Role {
    /// Whether this role may do `what`, in a session that has a leader
    /// (`led`) or not. Old Studio's room: leader-only loads, transport and
    /// writes to the room; members edit; guests follow. Without a leader a
    /// member may also load and drive the transport.
    pub const fn may(self, what: Permission, led: bool) -> bool {
        match (self, what) {
            (Role::Leader, _) => true,
            (Role::Member, Permission::Edit) => true,
            (Role::Member, Permission::Load | Permission::Transport) => !led,
            (Role::Member, Permission::SetRoles) => false,
            (Role::Guest, Permission::Edit | Permission::Load | Permission::Transport | Permission::SetRoles) => false,
        }
    }
}

/// A person, or an agent working for one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PersonKind {
    Human,
    /// An agent editing through `person`'s MCP: listed while it works,
    /// with its own steps to undo, and always its person's role.
    Agent {
        person: PersonId,
    },
}

/// Someone in the session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Person {
    pub id: PersonId,
    pub name: String,
    pub kind: PersonKind,
    pub role: Role,
}

/// The `n`th hue round the colour wheel by the golden ratio, 0 to 359:
/// `n / φ`'s fraction of a turn (Fibonacci hashing: `n × 2⁶⁴/φ`, wrapping,
/// its top bits scaled to 360). One after another they never land near
/// each other for long (each falls in the widest gap left), and nothing
/// repeats every 360 as a remainder would.
fn golden_hue(n: u64) -> u16 {
    const STEP: u64 = 0x9E37_79B9_7F4A_7C15; // 2^64 / φ
    let turn = n.wrapping_mul(STEP) >> 32;
    ((turn * 360) >> 32) as u16
}

impl Person {
    /// Their colour from their id alone, 0 to 359, where no session says
    /// who else is here: ids one apart are a golden angle apart. (It was
    /// the id modulo 360: people 1, 2 and 3 were 1°, 2° and 3°, the same
    /// colour to the eye, and 1 and 361 exactly the same.) In a session,
    /// [`Session::hue_of`].
    pub fn hue(&self) -> u16 {
        golden_hue(self.id.0)
    }
}

/// What a device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Desktop,
    Browser,
    Phone,
    /// A headless engine, or the engine's command line and MCP.
    Engine,
}

/// Where someone's pointer is, in the document's units, never pixels:
/// everyone's window is a different size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pointer {
    /// Seconds from the song's start.
    pub seconds: f64,
    /// The track it's over, or none (the ruler, past the last track).
    #[serde(default)]
    pub track: Option<TrackId>,
    #[serde(default)]
    pub tool: timeline::Tool,
    /// How far down the track's row, 0 at the top to 1 at the foot: a
    /// fraction, so the same on every screen.
    #[serde(default)]
    pub down: f64,
}

/// Someone's playhead, at a moment: old live-doc's `PlayState`. Not
/// streamed: [`Playhead::seconds_at`] says where it is later.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Playhead {
    pub playing: bool,
    /// Where it was at `at_ms`, in seconds.
    pub seconds: f64,
    /// When that was, in the clock the session shares, in milliseconds.
    pub at_ms: f64,
    /// How fast it moves: 1 is real time.
    #[serde(default = "one")]
    pub rate: f64,
}

fn one() -> f64 {
    1.0
}

impl Playhead {
    /// Where the playhead is at `now_ms`: where it was, moved on by the
    /// time since if it's playing.
    pub fn seconds_at(&self, now_ms: f64) -> f64 {
        if self.playing {
            self.seconds + (now_ms - self.at_ms) / 1000.0 * self.rate
        } else {
            self.seconds
        }
    }
}

/// What one person is doing on one device right now. Sent live, never
/// saved, gone when they leave.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Presence {
    /// Held controls live only as long as this device's presence. Old peers
    /// ignore them. A new presence without them releases every control.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mixer: Vec<automation_writing::UnderWay>,
    /// Their edit cursor, time selection, loop range and selection:
    /// `timeline`'s, as their arrangement has them.
    #[serde(default)]
    pub timeline: timeline::Presence,
    #[serde(default)]
    pub pointer: Option<Pointer>,
    /// Their playhead, playing or where it stands: the song's, in seconds.
    /// Who has only the song's chart open follows it.
    #[serde(default)]
    pub playhead: Option<Playhead>,
    /// What they're in the middle of in the arrangement (a marquee, an item
    /// on its way): sent with the pointer, at its rate, while it lasts.
    #[serde(default)]
    pub gesture: Option<timeline::Gesture>,
    /// What they've selected in the MIDI editor (`midi-selection`): drawn
    /// in their colour on everyone else's editor, never saved.
    #[serde(default)]
    pub midi: midi_selection::MidiSelection,
    /// Where they are in the song's chart (Keyflow's page and text): drawn
    /// in their colour on everyone else's chart, never saved.
    #[serde(default)]
    pub chart: chart_presence::ChartPresence,
    /// The stretch of the song their arrangement shows: what whoever follows
    /// them sees too. None from a window that shows no arrangement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub looking: Option<follow::Looking>,
    /// What they're doing in a MIDI item's editor: their tool, the notes in
    /// their hand and what their roll shows. None while none is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_midi: Option<in_midi::InMidi>,
    /// What they have open outside the views above: drawn as their tag on
    /// its row on everyone else's screen, never saved. Old peers ignore it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open: Vec<Open>,
    /// Where they sit in the band or the crew tonight. Given by
    /// [`SessionAction::Seat`]; a person has one, on every device of theirs.
    /// Old peers ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<Seat>,
    /// What they said is theirs for now ([`claims`]). Old peers ignore it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub claims: Vec<claims::Claim>,
}

/// A seat someone was given: what its screen and its parts are.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Seat {
    /// Of the seats' vocabulary (`people::DEFAULT`): `guitar`, `foh`.
    pub id: String,
    /// What it's called tonight: `Guitar 2`.
    pub name: String,
}

/// One thing a person has open or in hand, by its place in the song.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Open {
    /// An effect's or an instrument's own controls, by its block's id.
    Effect { block: u64 },
    /// A clip picked in a lighting item's cue editor.
    Clip { item: item::ItemId, clip: u32 },
}

/// One person on one device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Device {
    pub author: Author,
    pub kind: DeviceKind,
    pub presence: Presence,
    /// When it was last heard from, in the session's clock (ms).
    pub heard_ms: f64,
    /// When its person last did something, by the same clock: being heard
    /// from, or a playhead moving on, isn't doing anything.
    #[serde(default)]
    pub did_ms: f64,
    /// What somebody else ended of what it claims: it counts no more until
    /// this device stops saying it and says it again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub broken: Vec<claims::Target>,
}

/// Who is here and what each is doing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Session {
    /// Everyone here, by id.
    people: Vec<Person>,
    /// Each person's devices, by author.
    devices: Vec<Device>,
    /// Who follows whom: (follower, followed).
    following: Vec<(PersonId, PersonId)>,
    /// Everyone hears one transport (old `SESSION_TOGETHER_TRANSPORT`),
    /// or each plays on their own.
    pub together: bool,
}

impl Session {
    pub fn people(&self) -> &[Person] {
        &self.people
    }

    pub fn person(&self, id: PersonId) -> Option<&Person> {
        self.people.iter().find(|person| person.id == id)
    }

    /// The colour everyone draws `person` in, 0 to 359: by their place
    /// among the people here in id order, a golden angle apart, so no two
    /// people here share a colour (or come near: 0, 222, 84, 307, 169…),
    /// and every screen, seeing the same people, draws the same. Someone
    /// not here: their own [`Person::hue`].
    pub fn hue_of(&self, person: PersonId) -> u16 {
        let mut ids: Vec<PersonId> = self.people.iter().map(|person| person.id).collect();
        ids.sort_unstable();
        ids.dedup();
        match ids.binary_search(&person) {
            Ok(place) => golden_hue(place as u64),
            Err(_) => golden_hue(person.0),
        }
    }

    pub fn devices(&self) -> &[Device] {
        &self.devices
    }

    pub fn device(&self, author: Author) -> Option<&Device> {
        self.devices.iter().find(|device| device.author == author)
    }

    /// The devices `person` is on.
    pub fn devices_of(&self, person: PersonId) -> impl Iterator<Item = &Device> {
        self.devices.iter().filter(move |device| device.author.person == person)
    }

    /// Who leads, if anyone.
    pub fn leader(&self) -> Option<PersonId> {
        self.people
            .iter()
            .find(|person| person.role == Role::Leader)
            .map(|person| person.id)
    }

    /// Where `person` sits, if they were given a seat.
    pub fn seat_of(&self, person: PersonId) -> Option<&Seat> {
        self.devices_of(person).find_map(|device| device.presence.seat.as_ref())
    }

    /// Whom `person` follows.
    pub fn follows(&self, person: PersonId) -> Option<PersonId> {
        self.following
            .iter()
            .find(|(follower, _)| *follower == person)
            .map(|(_, followed)| *followed)
    }

    /// Where `person` looks: on the device heard from last, of those that
    /// show an arrangement.
    pub fn looks(&self, person: PersonId) -> Option<follow::Looking> {
        self.devices_of(person)
            .filter(|device| device.presence.looking.is_some())
            .max_by(|one, other| one.heard_ms.total_cmp(&other.heard_ms))
            .and_then(|device| device.presence.looking)
    }

    /// What `person` does in the MIDI editor: on the device heard from last,
    /// of those that have one open.
    pub fn in_midi(&self, person: PersonId) -> Option<&in_midi::InMidi> {
        self.devices_of(person)
            .filter(|device| device.presence.in_midi.is_some())
            .max_by(|one, other| one.heard_ms.total_cmp(&other.heard_ms))
            .and_then(|device| device.presence.in_midi.as_ref())
    }

    /// Everyone following `person`, directly.
    pub fn followers(&self, person: PersonId) -> impl Iterator<Item = PersonId> + '_ {
        self.following
            .iter()
            .filter(move |(_, followed)| *followed == person)
            .map(|(follower, _)| *follower)
    }

    /// Whether `person` may do `what` now. Someone who isn't here may do
    /// nothing.
    pub fn allows(&self, person: PersonId, what: Permission) -> bool {
        self.person(person)
            .is_some_and(|person| person.role.may(what, self.leader().is_some()))
    }

    /// [`allows`](Self::allows), as the refusal to give.
    pub fn check(&self, by: Author, what: Permission) -> Result<(), SessionError> {
        if self.person(by.person).is_none() {
            return Err(SessionError::NotHere { author: by });
        }
        if self.allows(by.person, what) {
            Ok(())
        } else {
            Err(SessionError::NotAllowed { person: by.person, what })
        }
    }

    /// The session without the devices not heard from within
    /// [`PRESENCE_TIMEOUT_MS`] of `now_ms`, and without anyone left with
    /// no device.
    pub fn expire(&self, now_ms: f64) -> Session {
        let mut next = self.clone();
        next.devices.retain(|device| now_ms - device.heard_ms <= PRESENCE_TIMEOUT_MS);
        next.settle()
    }

    /// Drop the people with no device left, their agents, what they
    /// follow and who follows them.
    fn settle(mut self) -> Session {
        loop {
            let gone: Vec<PersonId> = self
                .people
                .iter()
                .filter(|person| {
                    let no_device = !self.devices.iter().any(|device| device.author.person == person.id);
                    let orphan = matches!(person.kind, PersonKind::Agent { person: owner } if !self.people.iter().any(|p| p.id == owner));
                    no_device || orphan
                })
                .map(|person| person.id)
                .collect();
            if gone.is_empty() {
                return self;
            }
            self.people.retain(|person| !gone.contains(&person.id));
            self.devices.retain(|device| !gone.contains(&device.author.person));
            self.following
                .retain(|(follower, followed)| !gone.contains(follower) && !gone.contains(followed));
        }
    }

    /// The session after `by` does `action`, or why it's refused.
    pub fn apply(&self, by: Author, action: &SessionAction) -> Result<Session, SessionError> {
        let mut next = self.clone();
        match action {
            SessionAction::Join {
                name,
                kind,
                role,
                device,
                at_ms,
            } => {
                check_time(*at_ms)?;
                check_name(name)?;
                if self.device(by).is_some() {
                    return Err(SessionError::AlreadyHere { author: by });
                }
                let role = match kind {
                    // An agent takes its person's role, whatever it asked for.
                    PersonKind::Agent { person } => match self.person(*person) {
                        Some(owner) if owner.role == *role => *role,
                        Some(owner) => {
                            return Err(SessionError::RoleDiffers {
                                person: *person,
                                role: owner.role,
                            });
                        }
                        None => return Err(SessionError::NoSuchPerson { person: *person }),
                    },
                    PersonKind::Human => *role,
                };
                match self.person(by.person) {
                    // Another device of someone already here: their role stays.
                    Some(here) if here.role != role => {
                        return Err(SessionError::RoleDiffers {
                            person: here.id,
                            role: here.role,
                        });
                    }
                    Some(_) => {}
                    None => {
                        if let (Role::Leader, Some(leader)) = (role, self.leader()) {
                            return Err(SessionError::LeaderAlreadyHere { leader });
                        }
                        next.people.push(Person {
                            id: by.person,
                            name: name.clone(),
                            kind: *kind,
                            role,
                        });
                        next.people.sort_by_key(|person| person.id);
                    }
                }
                next.devices.push(Device {
                    author: by,
                    kind: *device,
                    presence: Presence::default(),
                    heard_ms: *at_ms,
                    did_ms: *at_ms,
                    broken: Vec::new(),
                });
                next.devices.sort_by_key(|device| device.author);
            }
            SessionAction::Leave => {
                if self.device(by).is_none() {
                    return Err(SessionError::NotHere { author: by });
                }
                next.devices.retain(|device| device.author != by);
                next = next.settle();
            }
            SessionAction::SetPresence { presence, at_ms } => {
                check_time(*at_ms)?;
                check_presence(presence)?;
                let device = next
                    .devices
                    .iter_mut()
                    .find(|device| device.author == by)
                    .ok_or(SessionError::NotHere { author: by })?;
                device.hears(presence, *at_ms);
            }
            SessionAction::Claim { what, strength, at_ms } => {
                next.claim(
                    by,
                    claims::Claim {
                        what: *what,
                        strength: *strength,
                        since_ms: *at_ms,
                    },
                )?;
            }
            SessionAction::ReleaseClaim { what } => next.release(by, *what)?,
            SessionAction::BreakClaim { person, what } => next.break_claim(by, *person, *what)?,
            SessionAction::Follow { whom } => {
                self.check_here(by)?;
                next.following.retain(|(follower, _)| *follower != by.person);
                if let Some(whom) = *whom {
                    if self.person(whom).is_none() {
                        return Err(SessionError::NoSuchPerson { person: whom });
                    }
                    if whom == by.person {
                        return Err(SessionError::FollowingThemselves);
                    }
                    // Following someone who (through others) follows you would go round for ever.
                    let mut at = whom;
                    while let Some(followed) = next.follows(at) {
                        if followed == by.person {
                            return Err(SessionError::FollowLoop { through: at });
                        }
                        at = followed;
                    }
                    next.following.push((by.person, whom));
                    next.following.sort();
                }
            }
            SessionAction::Gather => {
                self.check(by, Permission::Transport)?;
                next.following.clear();
                let others = next
                    .people
                    .iter()
                    .filter(|one| one.id != by.person && one.kind == PersonKind::Human);
                next.following.extend(others.map(|one| (one.id, by.person)));
                next.following.sort();
            }
            SessionAction::SetRole { person, role } => {
                self.check(by, Permission::SetRoles)?;
                let target = self.person(*person).ok_or(SessionError::NoSuchPerson { person: *person })?;
                if let PersonKind::Agent { person: owner } = target.kind {
                    return Err(SessionError::RoleDiffers {
                        person: owner,
                        role: self.person(owner).map_or(target.role, |owner| owner.role),
                    });
                }
                for one in &mut next.people {
                    // Handing over: the old leader becomes a member.
                    if *role == Role::Leader && one.role == Role::Leader && one.id != *person {
                        one.role = Role::Member;
                    }
                }
                for one in &mut next.people {
                    let theirs = one.id == *person || matches!(one.kind, PersonKind::Agent { person: owner } if owner == *person);
                    if theirs {
                        one.role = *role;
                    }
                }
                // An old leader's agents follow them down.
                let roles: Vec<(PersonId, Role)> = next.people.iter().map(|one| (one.id, one.role)).collect();
                for one in &mut next.people {
                    if let PersonKind::Agent { person: owner } = one.kind
                        && let Some((_, role)) = roles.iter().find(|(id, _)| *id == owner)
                    {
                        one.role = *role;
                    }
                }
            }
            SessionAction::Seat { person, seat } => {
                self.check_here(by)?;
                if self.person(*person).is_none() {
                    return Err(SessionError::NoSuchPerson { person: *person });
                }
                if *person != by.person {
                    self.check(by, Permission::Load)?;
                }
                if let Some(seat) = seat {
                    check_name(&seat.id)?;
                    check_name(&seat.name)?;
                }
                for device in next.devices.iter_mut().filter(|device| device.author.person == *person) {
                    device.presence.seat = seat.clone();
                }
            }
            SessionAction::Rename { name } => {
                self.check_here(by)?;
                check_name(name)?;
                let person = next
                    .people
                    .iter_mut()
                    .find(|person| person.id == by.person)
                    .expect("checked: they're here");
                person.name = name.clone();
            }
            SessionAction::SetTogether { together } => {
                self.check(by, Permission::Transport)?;
                next.together = *together;
            }
        }
        Ok(next)
    }

    fn check_here(&self, by: Author) -> Result<(), SessionError> {
        if self.device(by).is_some() {
            Ok(())
        } else {
            Err(SessionError::NotHere { author: by })
        }
    }
}

fn check_time(at: f64) -> Result<(), SessionError> {
    if at.is_finite() {
        Ok(())
    } else {
        Err(SessionError::NotATime { at })
    }
}

fn check_name(name: &str) -> Result<(), SessionError> {
    if name.trim().is_empty() {
        Err(SessionError::NoName)
    } else {
        Ok(())
    }
}

/// A presence is in the document's units: every time is a time, every
/// stretch has length, a playhead moves at a real rate.
fn check_presence(presence: &Presence) -> Result<(), SessionError> {
    let timeline = &presence.timeline;
    check_time(timeline.edit_cursor)?;
    for range in [timeline.time_selection, timeline.loop_range].into_iter().flatten() {
        check_time(range.start)?;
        check_time(range.end)?;
        if range.end <= range.start {
            return Err(SessionError::EmptyRange {
                start: range.start,
                end: range.end,
            });
        }
    }
    if let Some(pointer) = presence.pointer {
        check_time(pointer.seconds)?;
    }
    if let Some(playhead) = presence.playhead {
        check_time(playhead.seconds)?;
        check_time(playhead.at_ms)?;
        if !(playhead.rate.is_finite() && playhead.rate > 0.0) {
            return Err(SessionError::BadRate { rate: playhead.rate });
        }
    }
    if let Some(looking) = presence.looking.filter(|looking| !looking.is_somewhere()) {
        return Err(SessionError::EmptyRange {
            start: looking.from,
            end: looking.to,
        });
    }
    let looks = presence.in_midi.as_ref().and_then(|midi| midi.looks);
    if let Some(looks) = looks.filter(|looks| !looks.is_somewhere()) {
        return Err(SessionError::EmptyRange {
            start: looks.from,
            end: looks.to,
        });
    }
    claims::check(&presence.claims)
}

/// Everything anyone can do to the session, as the author it comes from.
/// As JSON an action is `{"action": "follow", "whom": 2}`.
///
/// Covers old Studio's room and live-session people: `ROOM_JOIN` and
/// `SESSION_TOGETHER_JOIN`'s joining (join), `ROOM_LEAVE` and
/// `SESSION_TOGETHER_LEAVE` (leave), presence (set_presence), following
/// the leader (follow), `ROOM_LEAD`'s handing over (set_role), and
/// `SESSION_TOGETHER_TRANSPORT` (set_together).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum SessionAction {
    /// Arrive on a device, with a name and a role (the role the carrier's
    /// door admitted them as: the room's pass for a member, the guests'
    /// pass for a guest). `at_ms` is the session's clock.
    Join {
        name: String,
        #[serde(default = "human")]
        kind: PersonKind,
        role: Role,
        device: DeviceKind,
        at_ms: f64,
    },
    /// Leave from this device. Someone with no device left has gone, with
    /// their agents.
    Leave,
    /// Say what you're doing now. Also how a device says it's still here.
    SetPresence { presence: Presence, at_ms: f64 },
    /// Say that something is yours for now. Soft, the others see it. Hard,
    /// they can't change it until you release it, leave or go quiet.
    Claim {
        what: claims::Target,
        strength: claims::Strength,
        at_ms: f64,
    },
    /// Say that something is no longer yours.
    ReleaseClaim { what: claims::Target },
    /// End what someone else holds: the leader does (any member, without
    /// one), and a person their own agent's.
    BreakClaim { person: PersonId, what: claims::Target },
    /// Follow someone (their view and playhead), or no one.
    Follow {
        #[serde(default)]
        whom: Option<PersonId>,
    },
    /// Bring everyone here: they all follow whoever says so, until they look
    /// elsewhere themselves. For whoever drives the transport.
    Gather,
    /// Give someone a role. Making someone the leader hands the lead over.
    SetRole { person: PersonId, role: Role },
    /// Take a seat of the band or the crew, or give someone theirs (whoever
    /// may choose what everyone has open: the leader, when there is one);
    /// none: they get up. Their screens open on what that seat needs.
    Seat {
        person: PersonId,
        #[serde(default)]
        seat: Option<Seat>,
    },
    /// Change your name.
    Rename { name: String },
    /// Play one transport together, or each on your own.
    SetTogether { together: bool },
}

impl SessionAction {
    /// This, heard at `now_ms` on this device's clock. The time it came with
    /// is its sender's (one counts from its start, another from 1970): by it,
    /// everyone would be long gone, or here for ever.
    /// A claim's is left alone: every copy settles two taken at once by it, so
    /// it has to be the same number everywhere.
    #[must_use]
    pub fn heard_at(mut self, now_ms: f64) -> SessionAction {
        if let SessionAction::Join { at_ms, .. } | SessionAction::SetPresence { at_ms, .. } = &mut self {
            *at_ms = now_ms;
        }
        self
    }
}

fn human() -> PersonKind {
    PersonKind::Human
}

/// Why a session action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum SessionError {
    #[error("person {} on device {} isn't here", author.person.0, author.device.0)]
    NotHere { author: Author },
    #[error("person {} is already here on device {}", author.person.0, author.device.0)]
    AlreadyHere { author: Author },
    #[error("person {} isn't here", person.0)]
    NoSuchPerson { person: PersonId },
    #[error("person {} already leads; they can hand the lead over", leader.0)]
    LeaderAlreadyHere { leader: PersonId },
    #[error("person {} is here as {role:?}, and an agent or another device of theirs has their role", person.0)]
    RoleDiffers { person: PersonId, role: Role },
    #[error("person {} may not {what:?} here", person.0)]
    NotAllowed { person: PersonId, what: Permission },
    #[error("no one follows themselves")]
    FollowingThemselves,
    #[error("that would follow round in a circle, through person {}", through.0)]
    FollowLoop { through: PersonId },
    #[error("a name can't be empty")]
    NoName,
    #[error("{at} isn't a time")]
    NotATime { at: f64 },
    #[error("from {start} s to {end} s is no stretch of time")]
    EmptyRange { start: f64, end: f64 },
    #[error("a playhead can't move at a rate of {rate}")]
    BadRate { rate: f64 },
    #[error("person {} is working on that. Wait until they're done, or end their claim", by.0)]
    Claimed { by: PersonId, what: claims::Target },
    #[error("person {} is holding this control", by.0)]
    Held { by: PersonId },
    #[error("one device claims at most {} things at once", claims::MOST_CLAIMS)]
    TooManyClaims,
    #[error("person {} doesn't claim that", person.0)]
    NotClaimed { person: PersonId, what: claims::Target },
}

/// What a device does for its session: the session's actions by whoever
/// asks, read back as [`Session`]; this device's sync lock; and its
/// connection (share, connect by invite, leave). Never saved: a host's
/// whole state is Presence and Room state, gone when it goes.
///
/// **Its rules** (`session-conformance`): a session action does what
/// [`Session::apply`] says and a refused one changes nothing; the lock is
/// `sync`'s [`Hold`](sync::Hold) rule, the connection `carrier`'s
/// [`Connection::apply`](carrier::Connection::apply); and an invite reaches
/// only this machine ([`carrier::Invite::loopback_port`]): nothing beyond
/// 127.0.0.1.
#[architect::service]
pub trait SessionHost {
    /// Who is here and what each is doing, now.
    #[traced(skip)]
    fn session(&self) -> Session;

    /// Run `action` as `by`: it goes to everyone in the session.
    fn act(&self, by: Author, action: SessionAction) -> Result<(), SessionError>;

    /// Lock or unlock this device's sync.
    fn sync(&self, action: sync::SyncAction) -> Result<(), sync::SyncError>;

    /// Whether this device's sync is locked, and what waits each way
    /// (made here, arrived): `sync::Hold::waiting`.
    #[traced(skip)]
    fn held(&self) -> (bool, usize, usize);

    /// Share this device's session, connect to someone's by invite, or leave.
    fn connect(&self, action: carrier::ConnectionAction) -> Result<(), carrier::CarrierError>;

    /// This device's connection, as its collaboration control shows it.
    #[traced(skip)]
    fn status(&self) -> carrier::ConnectionStatus;
}

/// The JSON Schema of [`SessionAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(SessionAction)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod hue_tests {
    use super::*;

    fn session_of(ids: &[u64]) -> Session {
        let mut session = Session::default();
        for id in ids {
            session.people.push(Person {
                id: PersonId(*id),
                name: alloc::format!("person {id}"),
                kind: PersonKind::Human,
                role: Role::Member,
            });
        }
        session
    }

    /// The degrees between two hues round the wheel.
    fn apart(a: u16, b: u16) -> u16 {
        let d = a.abs_diff(b);
        d.min(360 - d)
    }

    /// Everyone here gets a colour of their own, well apart, whatever
    /// their ids (1 and 361 were the same colour; 1, 2 and 3 a degree
    /// apart), and every screen, with the same people, draws the same.
    #[test]
    fn no_two_people_here_share_a_colour() {
        let session = session_of(&[361, 1, 2, 3]);
        let hues: Vec<u16> = [1, 2, 3, 361].iter().map(|id| session.hue_of(PersonId(*id))).collect();
        assert_eq!(hues, [0, 222, 84, 307], "a golden angle apart, in id order");
        let crowd = session_of(&(1..=32).map(|n| n * 360 + 7).collect::<Vec<_>>());
        let hues: Vec<u16> = crowd.people().iter().map(|person| crowd.hue_of(person.id)).collect();
        for (i, a) in hues.iter().enumerate() {
            for b in &hues[i + 1..] {
                assert!(apart(*a, *b) >= 4, "32 people whose ids are all 7 modulo 360: {hues:?}");
            }
        }
        assert_eq!(
            session_of(&[3, 1, 2]).hue_of(PersonId(2)),
            session_of(&[1, 2, 3]).hue_of(PersonId(2)),
            "the same on every screen"
        );
    }

    /// Someone not in the session: by their id alone, ids one apart far
    /// apart.
    #[test]
    fn someone_not_here_has_a_colour_of_their_own() {
        let session = session_of(&[1]);
        assert_eq!(session.hue_of(PersonId(9)), golden_hue(9));
        assert!(apart(golden_hue(1), golden_hue(2)) > 90 && apart(golden_hue(2), golden_hue(3)) > 90);
        assert_ne!(golden_hue(1), golden_hue(361));
    }
}
