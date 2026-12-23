//! Everyone and every team: what a person does to them, when each is
//! refused, and the service that keeps them.

use alloc::{boxed::Box, collections::BTreeMap, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Access, KEY_MAX, OrgId, PeopleError, Person, PersonKey, SeatId, Team, TeamId};

/// Every person and every team.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct People {
    #[serde(default)]
    people: BTreeMap<PersonKey, Person>,
    #[serde(default)]
    teams: BTreeMap<TeamId, Team>,
}

/// Everything a person does to people and teams. As JSON
/// `{"action": "set_access", "team": "crew", "person": "amy-north", "access": "planner"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PeopleAction {
    /// Someone new, under a key and a name nobody has.
    AddPerson {
        person: Person,
    },
    RenamePerson {
        person: PersonKey,
        name: String,
    },
    /// What they can do, in the order they'd say it.
    SetSeats {
        person: PersonKey,
        seats: Vec<SeatId>,
    },
    /// How they're reached, their colour and notes: all three.
    DescribePerson {
        person: PersonKey,
        #[serde(default)]
        contact: String,
        #[serde(default)]
        colour: Option<u32>,
        #[serde(default)]
        notes: String,
    },
    /// This person signs in as `account` (its id at the account server);
    /// none: they have no account.
    LinkAccount {
        person: PersonKey,
        #[serde(default)]
        account: Option<String>,
    },
    /// Refused while a team, or anything else, names them.
    RemovePerson {
        person: PersonKey,
    },
    /// A new team, of its owner alone.
    CreateTeam {
        team: TeamId,
        name: String,
        owner: PersonKey,
    },
    /// This team is organisation `org` at the account server; none: it isn't one.
    LinkOrganisation {
        team: TeamId,
        #[serde(default)]
        org: Option<OrgId>,
    },
    AddToTeam {
        team: TeamId,
        person: PersonKey,
        #[serde(default)]
        access: Access,
    },
    /// Refused when it would leave the team with no owner.
    SetAccess {
        team: TeamId,
        person: PersonKey,
        access: Access,
    },
    /// Refused when it would leave the team with no owner.
    RemoveFromTeam {
        team: TeamId,
        person: PersonKey,
    },
    /// The team goes; its people stay.
    RemoveTeam {
        team: TeamId,
    },
}

/// What else names a person that [`People`] can't see (a setlist's lineup,
/// an event's crew), said in words (``setlist `sunday` ``); none: nothing
/// does. Whoever makes a store hands it this, so a person still on a
/// lineup isn't removed from under it.
pub type Elsewhere = Box<dyn Fn(&PersonKey) -> Option<String> + Send + Sync>;

impl People {
    pub fn from_parts(people: impl IntoIterator<Item = Person>, teams: impl IntoIterator<Item = Team>) -> People {
        People {
            people: people.into_iter().map(|person| (person.key.clone(), person)).collect(),
            teams: teams.into_iter().map(|team| (team.id.clone(), team)).collect(),
        }
    }

    /// Every person, by key.
    pub fn people(&self) -> impl Iterator<Item = &Person> {
        self.people.values()
    }

    pub fn person(&self, key: &PersonKey) -> Option<&Person> {
        self.people.get(key)
    }

    /// The person called `name`, letter case and the spaces around aside.
    pub fn named(&self, name: &str) -> Option<&Person> {
        self.people.values().find(|person| same_name(&person.name, name))
    }

    /// Whoever has `account`. One person, or none; more when files that
    /// disagree were synced in ([`sharing_an_account`]), and then nobody is
    /// certainly them.
    pub fn with_account(&self, account: &str) -> impl Iterator<Item = &Person> {
        self.people
            .values()
            .filter(move |person| person.account.as_deref() == Some(account))
    }

    /// Every team, by id.
    pub fn teams(&self) -> impl Iterator<Item = &Team> {
        self.teams.values()
    }

    pub fn team(&self, id: &TeamId) -> Option<&Team> {
        self.teams.get(id)
    }

    /// Someone new called `name`, or `name (2)`, `name (3)`… when that's
    /// taken, under a key of their own: what adding them won't refuse.
    pub fn newcomer(&self, name: &str) -> Person {
        let name = name.trim();
        let name = if name.is_empty() { "Someone" } else { name };
        let name = numbered(
            |n| if n == 1 { name.into() } else { alloc::format!("{name} ({n})") },
            |name| self.named(name).is_none(),
        );
        let base = key_for(&name);
        let key = numbered(
            |n| {
                if n == 1 {
                    return base.0.clone();
                }
                // Keys are ASCII: any byte is a place to cut.
                let end = alloc::format!("-{n}");
                alloc::format!("{}{end}", &base.0[..base.0.len().min(KEY_MAX - end.len())])
            },
            |key| !self.people.contains_key(&PersonKey::new(key)),
        );
        Person::named(&key, &name)
    }

    /// Everyone after `action`, or why it's refused; `elsewhere` is what
    /// else names a person (see [`Elsewhere`]).
    pub fn apply(&self, action: &PeopleAction, elsewhere: &dyn Fn(&PersonKey) -> Option<String>) -> Result<People, PeopleError> {
        let mut next = self.clone();
        match action {
            PeopleAction::AddPerson { person } => {
                if self.people.contains_key(&person.key) {
                    return Err(PeopleError::PersonTaken {
                        person: person.key.clone(),
                    });
                }
                self.name_is_free(&person.name, &person.key)?;
                next.put_person(person.clone())?;
            }
            PeopleAction::RenamePerson { person, name } => {
                self.name_is_free(name, person)?;
                next.put_person(Person {
                    name: name.clone(),
                    ..self.known(person)?.clone()
                })?;
            }
            PeopleAction::SetSeats { person, seats } => next.put_person(Person {
                seats: seats.clone(),
                ..self.known(person)?.clone()
            })?,
            PeopleAction::DescribePerson {
                person,
                contact,
                colour,
                notes,
            } => next.put_person(Person {
                contact: contact.clone(),
                colour: *colour,
                notes: notes.clone(),
                ..self.known(person)?.clone()
            })?,
            PeopleAction::LinkAccount { person, account } => next.put_person(Person {
                account: account.clone(),
                ..self.known(person)?.clone()
            })?,
            PeopleAction::RemovePerson { person } => {
                self.known(person)?;
                let on_a_team = || {
                    self.teams
                        .values()
                        .find(|team| team.member(person).is_some())
                        .map(|team| alloc::format!("team `{}`", team.id))
                };
                if let Some(by) = elsewhere(person).or_else(on_a_team) {
                    return Err(PeopleError::PersonInUse {
                        person: person.clone(),
                        by,
                    });
                }
                next.people.remove(person);
            }
            PeopleAction::CreateTeam { team, name, owner } => {
                if self.teams.contains_key(team) {
                    return Err(PeopleError::TeamTaken { team: team.clone() });
                }
                next.put_team(Team {
                    id: team.clone(),
                    name: name.clone(),
                    people: alloc::vec![crate::Member {
                        person: owner.clone(),
                        access: Access::Owner
                    }],
                    notes: String::new(),
                    org: None,
                })?;
            }
            PeopleAction::LinkOrganisation { team, org } => next.put_team(Team {
                org: org.clone(),
                ..self.known_team(team)?.clone()
            })?,
            PeopleAction::AddToTeam { team, person, access } => {
                let mut changed = self.known_team(team)?.clone();
                changed.people.push(crate::Member {
                    person: person.clone(),
                    access: *access,
                });
                next.put_team(changed)?;
            }
            PeopleAction::SetAccess { team, person, access } => {
                let mut changed = self.known_team(team)?.clone();
                changed.people[self.place(team, person)?].access = *access;
                next.put_team(changed)?;
            }
            PeopleAction::RemoveFromTeam { team, person } => {
                let mut changed = self.known_team(team)?.clone();
                changed.people.remove(self.place(team, person)?);
                next.put_team(changed)?;
            }
            PeopleAction::RemoveTeam { team } => {
                self.known_team(team)?;
                next.teams.remove(team);
            }
        }
        Ok(next)
    }

    fn known(&self, person: &PersonKey) -> Result<&Person, PeopleError> {
        self.people
            .get(person)
            .ok_or_else(|| PeopleError::NoSuchPerson { person: person.clone() })
    }

    fn known_team(&self, team: &TeamId) -> Result<&Team, PeopleError> {
        self.teams.get(team).ok_or_else(|| PeopleError::NoSuchTeam { team: team.clone() })
    }

    /// Where `person` is on `team`'s list.
    fn place(&self, team: &TeamId, person: &PersonKey) -> Result<usize, PeopleError> {
        let at = self.known_team(team)?.people.iter().position(|member| &member.person == person);
        at.ok_or_else(|| PeopleError::NotOnTeam {
            team: team.clone(),
            person: person.clone(),
        })
    }

    /// Whether nobody but `whose` is called `name`.
    fn name_is_free(&self, name: &str, whose: &PersonKey) -> Result<(), PeopleError> {
        match self
            .people
            .values()
            .find(|other| &other.key != whose && same_name(&other.name, name))
        {
            Some(other) => Err(PeopleError::NameTaken { name: other.name.clone() }),
            None => Ok(()),
        }
    }

    fn put_person(&mut self, person: Person) -> Result<(), PeopleError> {
        person.check_among(self.people.values())?;
        self.people.insert(person.key.clone(), person);
        Ok(())
    }

    fn put_team(&mut self, team: Team) -> Result<(), PeopleError> {
        team.check_change(self.teams.get(&team.id), |person| self.people.contains_key(person))?;
        self.teams.insert(team.id.clone(), team);
        Ok(())
    }
}

/// Each person whose account someone before them (by key) has too, and who:
/// what no action makes, but two machines' files can say. For a store to
/// report beside what it read.
pub fn sharing_an_account<'p>(people: impl IntoIterator<Item = &'p Person>) -> Vec<(&'p Person, &'p Person)> {
    let mut people: Vec<&Person> = people.into_iter().collect();
    people.sort_unstable_by_key(|person| &person.key);
    let mut first: BTreeMap<&str, &Person> = BTreeMap::new();
    let mut sharing = Vec::new();
    for person in people {
        let Some(account) = person.account.as_deref() else { continue };
        match first.get(account) {
            Some(other) => sharing.push((person, *other)),
            None => {
                first.insert(account, person);
            }
        }
    }
    sharing
}

fn same_name(one: &str, other: &str) -> bool {
    one.trim().to_lowercase() == other.trim().to_lowercase()
}

/// The first of `made(1)`, `made(2)`… that's `free`.
fn numbered(made: impl Fn(usize) -> String, free: impl Fn(&str) -> bool) -> String {
    let mut n = 1;
    loop {
        let one = made(n);
        if free(&one) {
            return one;
        }
        n += 1;
    }
}

/// The key a name makes: `Amy North` is `amy-north`; `person` for a name
/// with no letter or digit a key can hold.
pub fn key_for(name: &str) -> PersonKey {
    let mut key = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            key.push(c.to_ascii_lowercase());
        } else if !key.is_empty() && !key.ends_with('-') {
            key.push('-');
        }
    }
    key.truncate(KEY_MAX);
    let key = key.trim_end_matches('-');
    PersonKey::new(if key.is_empty() { "person" } else { key })
}

/// A person's or team's file that didn't load: which, where in it, and
/// why. Shown beside what did load; never stops the rest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PeopleProblem {
    pub path: String,
    pub line: u32,
    pub column: u32,
    pub why: String,
}

/// The people and teams, kept somewhere (the files: `people-files`).
/// Every answer is as of now.
#[architect::service(fake)]
pub trait PeopleStore {
    /// Run an action, by [`People::apply`]'s rule. Not recorded on its
    /// span: it holds phone numbers and accounts.
    #[traced(name = "people action")]
    fn execute(&self, action: PeopleAction) -> Result<(), PeopleError>;

    #[traced(skip)]
    fn people(&self) -> People;

    /// What didn't load, and why.
    #[traced(skip)]
    fn problems(&self) -> Vec<PeopleProblem>;
}

/// The JSON Schema of [`PeopleAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(PeopleAction)
}

#[cfg(test)]
mod tests;
