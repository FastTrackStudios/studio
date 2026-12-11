//! People, seats and teams, with no account needed (#983's first slice).
//!
//! - [`Person`]: a name in a plain file (`<key>.person`), with what they can
//!   do ([`SeatId`]s), how to reach them, a colour.
//! - [`Seat`]: what someone does in a band or a crew (Vocals, Guitar, Bass,
//!   FOH, Lights…), from one vocabulary, [`DEFAULT`]; each seat is in a
//!   [`Family`], which is also the team it's shown in (vocals in the
//!   Vocals team, tech in the crew, everything else in the Band).
//! - [`Team`]: a roster: the people a planner picks from (a school's
//!   students, a church's tech volunteers).
//!
//! Who sits where on one date is a lineup, the setlist's and the event's
//! (`setlist::Lineup`): this crate is only who people are and the words for
//! what they do, so charts, parts and the mixer's cue mixes can name seats
//! without knowing about setlists.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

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

/// A seat: its id, what it's called, its family.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Seat {
    pub id: SeatId,
    pub name: String,
    pub family: Family,
}

/// The vocabulary every lineup names its seats from.
pub const DEFAULT: &[(&str, &str, Family)] = &[
    ("vocals", "Vocals", Family::Vocals),
    ("lead-vocal", "Lead vocal", Family::Vocals),
    ("bgv", "BGV", Family::Vocals),
    ("choir", "Choir", Family::Vocals),
    ("guitar", "Guitar", Family::Guitar),
    ("acoustic-guitar", "Acoustic", Family::Guitar),
    ("bass", "Bass", Family::Bass),
    ("drums", "Drums", Family::Drums),
    ("percussion", "Percussion", Family::Drums),
    ("keys", "Keys", Family::Keys),
    ("piano", "Piano", Family::Keys),
    ("organ", "Organ", Family::Keys),
    ("synth", "Synth", Family::Keys),
    ("violin", "Violin", Family::Strings),
    ("viola", "Viola", Family::Strings),
    ("cello", "Cello", Family::Strings),
    ("trumpet", "Trumpet", Family::Brass),
    ("trombone", "Trombone", Family::Brass),
    ("horn", "Horn", Family::Brass),
    ("sax", "Sax", Family::Winds),
    ("flute", "Flute", Family::Winds),
    ("clarinet", "Clarinet", Family::Winds),
    ("music-director", "Music director", Family::Direction),
    ("worship-leader", "Worship leader", Family::Direction),
    ("tracks", "Tracks", Family::Direction),
    ("foh", "FOH", Family::Tech),
    ("monitors", "Monitors", Family::Tech),
    ("lights", "Lights", Family::Tech),
    ("video", "Video", Family::Tech),
    ("lyrics", "Lyrics", Family::Tech),
    ("stream", "Stream", Family::Tech),
    ("stage-manager", "Stage manager", Family::Tech),
    ("stagehand", "Stagehand", Family::Tech),
    ("producer", "Producer", Family::Tech),
    ("other", "Other", Family::Other),
];

/// Seat `id` of the vocabulary.
pub fn seat(id: &SeatId) -> Option<Seat> {
    DEFAULT.iter().find(|(key, ..)| *key == id.0).map(|(key, name, family)| Seat {
        id: SeatId::new(key),
        name: (*name).into(),
        family: *family,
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
        check_colour(self.colour)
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

/// A roster: the people a planner picks from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Team {
    pub id: TeamId,
    pub name: String,
    #[serde(default)]
    pub people: Vec<PersonKey>,
    #[serde(default)]
    pub notes: String,
}

impl Team {
    /// Whether it's a team of people in `known`, or the first thing wrong.
    pub fn check(&self, known: impl Fn(&PersonKey) -> bool) -> Result<(), PeopleError> {
        if !is_key(&self.id.0) {
            return Err(PeopleError::NotAKey { key: self.id.0.clone() });
        }
        if self.name.trim().is_empty() {
            return Err(PeopleError::NoName);
        }
        if let Some(unknown) = self.people.iter().find(|person| !known(person)) {
            return Err(PeopleError::NoSuchPerson { person: unknown.clone() });
        }
        let mut sorted: Vec<&PersonKey> = self.people.iter().collect();
        sorted.sort_unstable();
        match sorted.windows(2).find(|pair| pair[0] == pair[1]) {
            Some(pair) => Err(PeopleError::Twice { person: pair[0].clone() }),
            None => Ok(()),
        }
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

    #[test]
    fn a_team_names_people_who_exist_once_each() {
        let team = Team {
            id: TeamId::new("crew"),
            name: "Crew".into(),
            people: alloc::vec![PersonKey::new("a"), PersonKey::new("b")],
            notes: String::new(),
        };
        assert_eq!(team.check(|_| true), Ok(()));
        assert_eq!(
            team.check(|p| p.0 == "a"),
            Err(PeopleError::NoSuchPerson {
                person: PersonKey::new("b")
            })
        );
        let twice = Team {
            people: alloc::vec![PersonKey::new("a"), PersonKey::new("a")],
            ..team
        };
        assert_eq!(
            twice.check(|_| true),
            Err(PeopleError::Twice {
                person: PersonKey::new("a")
            })
        );
    }
}
