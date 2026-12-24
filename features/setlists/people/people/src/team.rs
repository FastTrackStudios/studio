//! A team: a roster, and what each person on it may do there.

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{OrgId, PeopleError, PersonKey, TeamId, is_key};

/// What someone may do in a team, least first. Kept here, not in the
/// account's organisation, so a team works with no account; signed in,
/// it's mirrored from the organisation (`people-account`). What each may
/// do is decided where it's asked, not here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// A sub, someone sitting in: what they're on, nothing else.
    Guest,
    /// On the team: what every member of a roster is unless it says more.
    #[default]
    Member,
    /// Plans: setlists, lineups, publishing.
    Planner,
    /// Runs the team: who's on it and what they may do.
    Owner,
}

/// Someone on a team. In JSON a plain member is only their key
/// (`"amy-north"`, as rosters always were), anyone else
/// `{"person": "amy-north", "access": "owner"}`; both read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "MemberJson", into = "MemberJson")]
pub struct Member {
    pub person: PersonKey,
    pub access: Access,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
enum MemberJson {
    Plain(PersonKey),
    With {
        person: PersonKey,
        #[serde(default)]
        access: Access,
    },
}

impl From<MemberJson> for Member {
    fn from(json: MemberJson) -> Member {
        match json {
            MemberJson::Plain(person) => person.into(),
            MemberJson::With { person, access } => Member { person, access },
        }
    }
}

impl From<Member> for MemberJson {
    fn from(Member { person, access }: Member) -> MemberJson {
        match access {
            Access::Member => MemberJson::Plain(person),
            Access::Guest | Access::Planner | Access::Owner => MemberJson::With { person, access },
        }
    }
}

impl JsonSchema for Member {
    fn schema_name() -> alloc::borrow::Cow<'static, str> {
        "Member".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        MemberJson::json_schema(generator)
    }
}

/// A plain member.
impl From<PersonKey> for Member {
    fn from(person: PersonKey) -> Member {
        Member {
            person,
            access: Access::Member,
        }
    }
}

/// A roster: the people a planner picks from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Team {
    pub id: TeamId,
    pub name: String,
    #[serde(default)]
    pub people: Vec<Member>,
    #[serde(default)]
    pub notes: String,
    /// The organisation it is at the account server, by its slug, when
    /// it's one: whose members `people-account` proposes for it.
    #[serde(default)]
    pub org: Option<OrgId>,
}

impl Team {
    /// Whether it's a team of people in `known`, or the first thing wrong.
    pub fn check(&self, known: impl Fn(&PersonKey) -> bool) -> Result<(), PeopleError> {
        if let Some(bad) = [Some(&self.id.0), self.org.as_ref().map(|org| &org.0)]
            .into_iter()
            .flatten()
            .find(|key| !is_key(key))
        {
            return Err(PeopleError::NotAKey { key: bad.clone() });
        }
        if self.name.trim().is_empty() {
            return Err(PeopleError::NoName);
        }
        if let Some(unknown) = self.people.iter().find(|member| !known(&member.person)) {
            return Err(PeopleError::NoSuchPerson {
                person: unknown.person.clone(),
            });
        }
        let mut sorted: Vec<&PersonKey> = self.people.iter().map(|member| &member.person).collect();
        sorted.sort_unstable();
        match sorted.windows(2).find(|pair| pair[0] == pair[1]) {
            Some(pair) => Err(PeopleError::Twice { person: pair[0].clone() }),
            None => Ok(()),
        }
    }

    /// [`check`](Self::check), and that a team that `was` owned still is: a
    /// team never loses its last owner. (A roster nobody owns may stay so.)
    pub fn check_change(&self, was: Option<&Team>, known: impl Fn(&PersonKey) -> bool) -> Result<(), PeopleError> {
        self.check(known)?;
        if was.is_some_and(Team::is_owned) && !self.is_owned() {
            return Err(PeopleError::LastOwner { team: self.id.clone() });
        }
        Ok(())
    }

    pub fn member(&self, person: &PersonKey) -> Option<&Member> {
        self.people.iter().find(|member| &member.person == person)
    }

    fn is_owned(&self) -> bool {
        self.people.iter().any(|member| member.access == Access::Owner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_team_names_people_who_exist_once_each() {
        let team = Team {
            id: TeamId::new("crew"),
            name: "Crew".into(),
            people: alloc::vec![PersonKey::new("a").into(), PersonKey::new("b").into()],
            notes: String::new(),
            org: None,
        };
        assert_eq!(team.check(|_| true), Ok(()));
        assert_eq!(
            team.check(|p| p.0 == "a"),
            Err(PeopleError::NoSuchPerson {
                person: PersonKey::new("b")
            })
        );
        let twice = Team {
            people: alloc::vec![PersonKey::new("a").into(), PersonKey::new("a").into()],
            ..team
        };
        assert_eq!(
            twice.check(|_| true),
            Err(PeopleError::Twice {
                person: PersonKey::new("a")
            })
        );
    }

    #[test]
    fn access_goes_from_least_to_most() {
        assert!(Access::Guest < Access::Member && Access::Member < Access::Planner && Access::Planner < Access::Owner);
        assert_eq!(Access::default(), Access::Member);
    }
}
