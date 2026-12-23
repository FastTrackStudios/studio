//! People, seats and teams, with no account needed (#983).
//!
//! - [`Person`]: a name in a plain file (`<key>.person`), with what they can
//!   do ([`SeatId`]s), how to reach them, a colour, and the account they
//!   sign in with when they have one.
//! - [`Seat`]: what someone does in a band or a crew (Vocals, Guitar, Bass,
//!   FOH, Lights…), from one vocabulary, [`DEFAULT`]; each seat is in a
//!   [`Family`], which is also the team it's shown in (vocals in the
//!   Vocals team, tech in the crew, everything else in the Band).
//! - [`Team`]: a roster: the people a planner picks from (a school's
//!   students, a church's tech volunteers), each with what they may do in
//!   it ([`Access`]).
//! - [`People`]: everyone and every team, what a person does to them
//!   ([`PeopleAction`]), when each is refused ([`People::apply`]), and the
//!   service that keeps them ([`PeopleStore`]).
//!
//! Who sits where on one date is a lineup, the setlist's and the event's
//! (`setlist::Lineup`): this crate is only who people are and the words for
//! what they do, so charts, parts and the mixer's cue mixes can name seats
//! without knowing about setlists.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod store;
mod team;
pub use store::*;
pub use team::{Access, Member, Team};

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The longest a key may be.
pub const KEY_MAX: usize = 64;

/// Letters, digits, `-` and `_`, at most [`KEY_MAX`]: the rule for every
/// key and id here (the same as songs' and setlists').
pub fn is_key(text: &str) -> bool {
    !text.is_empty() && text.len() <= KEY_MAX && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A person's key, written in their file: `amy-north`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PersonKey(pub String);

/// A seat of the vocabulary: `guitar`, `foh`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct SeatId(pub String);

/// A team's id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct TeamId(pub String);

macro_rules! shown {
    ($($id:ty),*) => {$(
        impl core::fmt::Display for $id {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.write_str(&self.0)
            }
        }
        impl $id {
            pub fn new(text: &str) -> $id {
                Self(text.into())
            }
        }
    )*};
}
/// An organization's id: a church, a school, a band.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct OrgId(pub String);

shown!(PersonKey, SeatId, TeamId, OrgId);

/// What kind of thing a seat is: how a theme draws it, and the team it's
/// shown in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    Vocals,
    Guitar,
    Bass,
    Drums,
    Keys,
    Strings,
    Brass,
    Winds,
    /// Sound, lights, video, the stage: the night's crew.
    Tech,
    /// Leading the band: a music director, a worship leader.
    Direction,
    Other,
}

/// The team a family is shown in on an event's teams view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TeamKind {
    Vocals,
    Band,
    Tech,
}

impl Family {
    pub fn team(self) -> TeamKind {
        match self {
            Family::Vocals => TeamKind::Vocals,
            Family::Tech => TeamKind::Tech,
            Family::Guitar
            | Family::Bass
            | Family::Drums
            | Family::Keys
            | Family::Strings
            | Family::Brass
            | Family::Winds
            | Family::Direction
            | Family::Other => TeamKind::Band,
        }
    }
}

/// A seat: its id, what it's called, its family, and the instrument played
/// in it by its name in `music-catalog` (what colours it); none for a seat
/// that plays nothing (FOH, a music director).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Seat {
    pub id: SeatId,
    pub name: String,
    pub family: Family,
    #[serde(default)]
    pub instrument: Option<String>,
}

/// The vocabulary every lineup names its seats from: id, name, family, and
/// the instrument's name in `music-catalog`.
pub const DEFAULT: &[(&str, &str, Family, Option<&str>)] = &[
    ("vocals", "Vocals", Family::Vocals, Some("vocals")),
    ("lead-vocal", "Lead vocal", Family::Vocals, Some("lead vocals")),
    ("bgv", "BGV", Family::Vocals, Some("bgv")),
    ("choir", "Choir", Family::Vocals, Some("choir")),
    ("guitar", "Guitar", Family::Guitar, Some("guitar")),
    ("acoustic-guitar", "Acoustic", Family::Guitar, Some("acoustic guitar")),
    ("bass", "Bass", Family::Bass, Some("bass")),
    ("drums", "Drums", Family::Drums, Some("drums")),
    ("percussion", "Percussion", Family::Drums, Some("percussion")),
    ("keys", "Keys", Family::Keys, Some("keys")),
    ("piano", "Piano", Family::Keys, Some("piano")),
    ("organ", "Organ", Family::Keys, Some("organ")),
    ("synth", "Synth", Family::Keys, Some("synth")),
    ("violin", "Violin", Family::Strings, Some("violin")),
    ("viola", "Viola", Family::Strings, Some("viola")),
    ("cello", "Cello", Family::Strings, Some("cello")),
    ("trumpet", "Trumpet", Family::Brass, Some("trumpet")),
    ("trombone", "Trombone", Family::Brass, Some("trombone")),
    ("horn", "Horn", Family::Brass, Some("french horn")),
    ("sax", "Sax", Family::Winds, Some("horns")),
    ("flute", "Flute", Family::Winds, Some("flute")),
    ("clarinet", "Clarinet", Family::Winds, Some("clarinet")),
    ("music-director", "Music director", Family::Direction, None),
    ("worship-leader", "Worship leader", Family::Direction, None),
    ("tracks", "Tracks", Family::Direction, Some("tracks")),
    ("foh", "FOH", Family::Tech, None),
    ("monitors", "Monitors", Family::Tech, None),
    ("lights", "Lights", Family::Tech, None),
    ("video", "Video", Family::Tech, None),
    ("lyrics", "Lyrics", Family::Tech, None),
    ("stream", "Stream", Family::Tech, None),
    ("stage-manager", "Stage manager", Family::Tech, None),
    ("stagehand", "Stagehand", Family::Tech, None),
    ("producer", "Producer", Family::Tech, None),
    ("other", "Other", Family::Other, None),
];

/// Seat `id` of the vocabulary.
pub fn seat(id: &SeatId) -> Option<Seat> {
    DEFAULT
        .iter()
        .find(|(key, ..)| *key == id.0)
        .map(|(key, name, family, instrument)| Seat {
            id: SeatId::new(key),
            name: (*name).into(),
            family: *family,
            instrument: instrument.map(Into::into),
        })
}

/// Every seat of the vocabulary, in its order.
pub fn seats() -> Vec<Seat> {
    DEFAULT.iter().filter_map(|(key, ..)| seat(&SeatId::new(key))).collect()
}

/// A person: a name in a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Person {
    pub key: PersonKey,
    pub name: String,
    /// What they can do, in the order they'd say it.
    #[serde(default)]
    pub seats: Vec<SeatId>,
    /// A phone number, an email: however they're reached.
    #[serde(default)]
    pub contact: String,
    /// `0xrrggbb`.
    #[serde(default)]
    pub colour: Option<u32>,
    #[serde(default)]
    pub notes: String,
    /// Their account's id at the account server, once they've signed in
    /// and said this person is them; one account is one person.
    #[serde(default)]
    pub account: Option<String>,
}

impl Person {
    /// A person with only a key and a name.
    pub fn named(key: &str, name: &str) -> Person {
        Person {
            key: PersonKey::new(key),
            name: name.into(),
            seats: Vec::new(),
            contact: String::new(),
            colour: None,
            notes: String::new(),
            account: None,
        }
    }

    /// Whether every field holds what it may, or the first that doesn't.
    pub fn check(&self) -> Result<(), PeopleError> {
        if !is_key(&self.key.0) {
            return Err(PeopleError::NotAKey { key: self.key.0.clone() });
        }
        if self.name.trim().is_empty() {
            return Err(PeopleError::NoName);
        }
        if let Some(unknown) = self.seats.iter().find(|id| seat(id).is_none()) {
            return Err(PeopleError::NoSuchSeat { seat: unknown.clone() });
        }
        if self.account.as_deref().is_some_and(|account| account.trim().is_empty()) {
            return Err(PeopleError::NoAccount);
        }
        check_colour(self.colour)
    }

    /// [`check`](Self::check), and that nobody else among `people` has
    /// their account.
    pub fn check_among<'p>(&self, people: impl IntoIterator<Item = &'p Person>) -> Result<(), PeopleError> {
        self.check()?;
        let same = |other: &&Person| other.key != self.key && self.account.is_some() && other.account == self.account;
        match people.into_iter().find(same) {
            Some(other) => Err(PeopleError::AccountTaken { person: other.key.clone() }),
            None => Ok(()),
        }
    }
}

/// An organization: whose series and setlists they are. Anyone sees what
/// they're scheduled in; its admins see all of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Org {
    pub id: OrgId,
    pub name: String,
    /// Who sees and runs all of it.
    #[serde(default)]
    pub admins: Vec<PersonKey>,
    #[serde(default)]
    pub notes: String,
}

impl Org {
    /// Whether its fields hold what they may, or the first that doesn't.
    pub fn check(&self) -> Result<(), PeopleError> {
        if !is_key(&self.id.0) {
            return Err(PeopleError::NotAKey { key: self.id.0.clone() });
        }
        if self.name.trim().is_empty() {
            return Err(PeopleError::NoName);
        }
        Ok(())
    }

    /// Whether `person` runs it.
    pub fn is_admin(&self, person: &PersonKey) -> bool {
        self.admins.contains(person)
    }
}

fn check_colour(colour: Option<u32>) -> Result<(), PeopleError> {
    match colour {
        Some(colour) if colour > 0xff_ffff => Err(PeopleError::NotAColour { colour }),
        Some(_) | None => Ok(()),
    }
}

/// Why a person or team was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum PeopleError {
    #[error("`{key}` can't be a key: letters, digits, `-` and `_`, at most 64")]
    NotAKey { key: String },
    #[error("they need a name")]
    NoName,
    #[error("there's no seat `{seat}`")]
    NoSuchSeat { seat: SeatId },
    #[error("there's no person `{person}`")]
    NoSuchPerson { person: PersonKey },
    #[error("`{person}` is on the team twice")]
    Twice { person: PersonKey },
    #[error("{colour:#x} isn't a colour (0xrrggbb)")]
    NotAColour { colour: u32 },
    #[error("an account id can't be empty")]
    NoAccount,
    #[error("that account is already `{person}`'s")]
    AccountTaken { person: PersonKey },
    #[error("there's already a person `{person}`")]
    PersonTaken { person: PersonKey },
    #[error("there's already someone called {name}")]
    NameTaken { name: String },
    #[error("`{person}` is still in {by}: take them out first")]
    PersonInUse { person: PersonKey, by: String },
    #[error("there's no team `{team}`")]
    NoSuchTeam { team: TeamId },
    #[error("there's already a team `{team}`")]
    TeamTaken { team: TeamId },
    #[error("`{person}` isn't on team `{team}`")]
    NotOnTeam { team: TeamId, person: PersonKey },
    #[error("team `{team}` would have no owner left: make someone else one first")]
    LastOwner { team: TeamId },
    /// The files couldn't be written (the store's): the words, and where.
    #[error("{path}: {why}")]
    Files { path: String, why: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_default_seat_is_found_once_and_has_a_name() {
        let all = seats();
        assert_eq!(all.len(), DEFAULT.len());
        for one in &all {
            assert!(is_key(&one.id.0) && !one.name.is_empty(), "{one:?}");
            assert_eq!(all.iter().filter(|other| other.id == one.id).count(), 1, "{} twice", one.id);
        }
        assert_eq!(seat(&SeatId::new("foh")).map(|s| s.family.team()), Some(TeamKind::Tech));
        assert_eq!(seat(&SeatId::new("bgv")).map(|s| s.family.team()), Some(TeamKind::Vocals));
        assert_eq!(seat(&SeatId::new("sax")).map(|s| s.family.team()), Some(TeamKind::Band));
        assert_eq!(seat(&SeatId::new("kazoo")), None);
    }

    #[test]
    fn a_person_is_refused_for_each_wrong_field() {
        let good = Person {
            seats: alloc::vec![SeatId::new("guitar"), SeatId::new("sax")],
            ..Person::named("amy-north", "Amy North")
        };
        assert_eq!(good.check(), Ok(()));
        assert_eq!(
            Person::named("amy north", "Amy").check(),
            Err(PeopleError::NotAKey { key: "amy north".into() })
        );
        assert_eq!(Person::named("amy", " ").check(), Err(PeopleError::NoName));
        let kazoo = Person {
            seats: alloc::vec![SeatId::new("kazoo")],
            ..good.clone()
        };
        assert_eq!(
            kazoo.check(),
            Err(PeopleError::NoSuchSeat {
                seat: SeatId::new("kazoo")
            })
        );
        let red = Person {
            colour: Some(0x100_0000),
            ..good
        };
        assert_eq!(red.check(), Err(PeopleError::NotAColour { colour: 0x100_0000 }));
    }
}
