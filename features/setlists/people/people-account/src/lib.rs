//! Where the people in files meet the account, so neither contract depends
//! on the other. Pure: no network, and nothing here changes anything; each
//! answer that would says which [`PeopleAction`]s do it.
//!
//! - [`person_id`]: a person's id in a session, the same on every machine
//!   that has their file.
//! - [`me_as_person`]: which person I am, signed in or not.
//! - [`propose`]: an organisation's members, as changes to a team.

use account::{AccountState, OrgRole, person_of};
use people::{Access, People, PeopleAction, PeopleError, Person, PersonKey, TeamId};
use session::PersonId;

/// `person`'s id in a session: their account's (`account::person_of`, what
/// they are when they sign in themselves), else one made from their key.
/// Never 0, the local person's.
pub fn person_id(person: &Person) -> PersonId {
    match &person.account {
        Some(account) => person_of(account),
        // No account server gives an id with a space in it, so a key never
        // makes someone's account's id.
        None => person_of(&format!("person {}", person.key)),
    }
}

/// Which person I am.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mine {
    /// This one.
    Known(PersonKey),
    /// Nobody yet: me, to add.
    New(Person),
    /// Signed in, and nobody has my account, but this person has my name
    /// and no account. Probably me: ask, and never give anyone access by a
    /// name alone (whoever signs up chooses theirs).
    SameName(PersonKey),
    /// These all have my account: files that disagree, synced in. Nobody is
    /// me until it's taken off all but one.
    Unclear(Vec<PersonKey>),
}

impl Mine {
    /// The person I am, when that's certain.
    pub fn known(&self) -> Option<&PersonKey> {
        match self {
            Mine::Known(person) => Some(person),
            Mine::New(_) | Mine::SameName(_) | Mine::Unclear(_) => None,
        }
    }

    /// What makes it certain, once I say so; none: it already is, or it
    /// takes choosing whose account it is.
    pub fn settle(&self, state: &AccountState) -> Option<PeopleAction> {
        match self {
            Mine::Known(_) | Mine::Unclear(_) => None,
            Mine::New(person) => Some(PeopleAction::AddPerson { person: person.clone() }),
            Mine::SameName(person) => Some(PeopleAction::LinkAccount {
                person: person.clone(),
                account: state.me.account.clone(),
            }),
        }
    }
}

/// Which of `people` I am. Signed out: whoever has the configured name
/// (`studio-config`'s `person`; this machine's own word for me, so the
/// name is enough). Signed in: whoever has my account.
pub fn me_as_person(state: &AccountState, people: &People) -> Mine {
    let me = &state.me;
    let named = people.named(&me.name);
    let Some(account) = &me.account else {
        return named.map_or_else(|| Mine::New(people.newcomer(&me.name)), |person| Mine::Known(person.key.clone()));
    };
    let mine: Vec<PersonKey> = people.with_account(account).map(|person| person.key.clone()).collect();
    match mine.as_slice() {
        [] => {}
        [one] => return Mine::Known(one.clone()),
        _ => return Mine::Unclear(mine),
    }
    match named.filter(|person| person.account.is_none()) {
        Some(person) => Mine::SameName(person.key.clone()),
        None => Mine::New(Person {
            account: Some(account.clone()),
            contact: me.email.clone().unwrap_or_default(),
            ..people.newcomer(&me.name)
        }),
    }
}

/// A member of an organisation, as the account server lists them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrgMember {
    /// Their account's id.
    pub account: String,
    pub name: String,
    pub email: Option<String>,
    pub role: OrgRole,
}

/// What a role in the organisation is in its team.
pub fn access_of(role: OrgRole) -> Access {
    match role {
        OrgRole::Owner => Access::Owner,
        OrgRole::Admin => Access::Planner,
        OrgRole::Member => Access::Member,
    }
}

/// One member's change to a team: who, why, and the actions that do it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub person: PersonKey,
    pub why: Why,
    pub actions: Vec<PeopleAction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Nobody here is them: a new person, on the team.
    New,
    /// Someone here with no account has their email, or their name:
    /// probably them, so ask.
    LooksLike,
    /// A person here, not on the team yet.
    NotOnTeam,
    /// On the team, with another access than their role gives.
    Access,
}

/// What would make `team` its organisation's `members`: each member not in
/// it added, and the access of those who are mirrored from their role. Who
/// is on the team and not a member is left alone (they may have no
/// account), and so is a member whose account several people here have. Accepting every proposal in order is never refused. Owners
/// come first, so another may stop being one; a team's only owner stays
/// one when no member is.
///
/// # Errors
///
/// There's no such team.
pub fn propose(people: &People, team: &TeamId, members: &[OrgMember]) -> Result<Vec<Proposal>, PeopleError> {
    if people.team(team).is_none() {
        return Err(PeopleError::NoSuchTeam { team: team.clone() });
    }
    let mut members: Vec<&OrgMember> = members.iter().collect();
    members.sort_by_key(|member| std::cmp::Reverse(access_of(member.role)));
    // Each proposal is made on top of the ones before it, so two members
    // of one name are two people.
    let mut then = people.clone();
    let mut proposals = Vec::new();
    for member in members {
        let Some(proposal) = proposal(&then, team, member) else { continue };
        // Nobody is removed, so nothing that names them elsewhere matters.
        let made = proposal
            .actions
            .iter()
            .try_fold(then.clone(), |then, action| then.apply(action, &|_| None));
        // Refused: the team's last owner, with no owner among the members.
        let Ok(made) = made else { continue };
        then = made;
        proposals.push(proposal);
    }
    Ok(proposals)
}

fn proposal(people: &People, team: &TeamId, member: &OrgMember) -> Option<Proposal> {
    let access = access_of(member.role);
    let on = |person: &PersonKey| people.team(team).and_then(|team| team.member(person)).map(|on| on.access);
    let theirs: Vec<&Person> = people.with_account(&member.account).collect();
    let (person, why, first) = match theirs.as_slice() {
        [person] => match on(&person.key) {
            Some(now) if now == access => return None,
            Some(_) => (person.key.clone(), Why::Access, None),
            None => (person.key.clone(), Why::NotOnTeam, None),
        },
        [_, _, ..] => return None,
        [] => match looks_like(people, member) {
            Some(person) => {
                let link = PeopleAction::LinkAccount {
                    person: person.key.clone(),
                    account: Some(member.account.clone()),
                };
                (person.key.clone(), Why::LooksLike, Some(link))
            }
            None => {
                let person = Person {
                    account: Some(member.account.clone()),
                    contact: member.email.clone().unwrap_or_default(),
                    ..people.newcomer(&member.name)
                };
                (person.key.clone(), Why::New, Some(PeopleAction::AddPerson { person }))
            }
        },
    };
    let join = match on(&person) {
        Some(now) if now == access => None,
        Some(_) => Some(PeopleAction::SetAccess {
            team: team.clone(),
            person: person.clone(),
            access,
        }),
        None => Some(PeopleAction::AddToTeam {
            team: team.clone(),
            person: person.clone(),
            access,
        }),
    };
    Some(Proposal {
        person,
        why,
        actions: first.into_iter().chain(join).collect(),
    })
}

/// Someone with no account who has the member's email, else their name.
fn looks_like<'p>(people: &'p People, member: &OrgMember) -> Option<&'p Person> {
    let unlinked = |person: &&Person| person.account.is_none();
    // A blank address is no address: most people here have none either.
    let email = member.email.as_deref().map(str::trim).filter(|email| !email.is_empty());
    let reached = email.and_then(|email| {
        let same = |person: &&Person| person.contact.trim().eq_ignore_ascii_case(email);
        people.people().filter(unlinked).find(same)
    });
    reached.or_else(|| people.named(&member.name).filter(unlinked))
}

#[cfg(test)]
mod tests;
