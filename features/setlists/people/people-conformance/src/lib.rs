//! What every [`PeopleStore`] promises. A store runs
//! `people_conformance::suite!(<make an empty one, given what else names a
//! person>)` in a test: the files in a fresh folder, the fake in memory.

use people::{Access, Elsewhere, OrgId, People, PeopleAction, PeopleError, PeopleStore, Person, PersonKey, SeatId, TeamId};

fn key(text: &str) -> PersonKey {
    PersonKey::new(text)
}

fn band() -> TeamId {
    TeamId::new("band")
}

fn nobody(_: &PersonKey) -> Option<String> {
    None
}

fn add(key: &str, name: &str) -> PeopleAction {
    PeopleAction::AddPerson {
        person: Person::named(key, name),
    }
}

/// Every action does what [`People::apply`] says: what's read back is the
/// rule's answer, step by step, with nothing that didn't load.
pub fn it_keeps_what_the_rule_decides<S: PeopleStore>(new: impl Fn(Elsewhere) -> S) {
    let store = new(Box::new(nobody));
    assert_eq!(store.people(), People::default(), "it starts empty");
    let (amy, lee) = (|| key("amy-north"), || key("lee-cho"));
    let steps = [
        add("amy-north", "Amy North"),
        PeopleAction::AddPerson {
            person: Person {
                seats: vec![SeatId::new("bass")],
                contact: "lee@example.com".into(),
                account: Some("u-lee".into()),
                ..Person::named("lee-cho", "Lee “Low” Cho")
            },
        },
        PeopleAction::RenamePerson {
            person: amy(),
            name: "Amy \"Ace\" North".into(),
        },
        PeopleAction::SetSeats {
            person: amy(),
            seats: vec![SeatId::new("lead-vocal"), SeatId::new("keys")],
        },
        PeopleAction::DescribePerson {
            person: amy(),
            contact: "555 0100".into(),
            colour: Some(0x3366ff),
            notes: "Two lines\nof notes".into(),
        },
        PeopleAction::LinkAccount {
            person: amy(),
            account: Some("u-amy".into()),
        },
        PeopleAction::LinkAccount {
            person: lee(),
            account: None,
        },
        PeopleAction::CreateTeam {
            team: band(),
            name: "The Band".into(),
            owner: amy(),
        },
        PeopleAction::LinkOrganisation {
            team: band(),
            org: Some(OrgId::new("the-band")),
        },
        PeopleAction::AddToTeam {
            team: band(),
            person: lee(),
            access: Access::Guest,
        },
        PeopleAction::SetAccess {
            team: band(),
            person: lee(),
            access: Access::Owner,
        },
        PeopleAction::RemoveFromTeam {
            team: band(),
            person: amy(),
        },
        PeopleAction::RemovePerson { person: amy() },
        PeopleAction::RemoveTeam { team: band() },
    ];
    for step in steps {
        let expected = store.people().apply(&step, &nobody).expect("each step is allowed");
        store.execute(step.clone()).expect("each step is allowed");
        assert_eq!(store.people(), expected, "after {step:?}");
        assert_eq!(store.problems(), [], "after {step:?}");
    }
    assert_eq!(store.people().people().count(), 1, "Lee is left");
}

/// A refused action changes nothing, and is refused for the rule's reason.
pub fn it_refuses_what_the_rule_refuses<S: PeopleStore>(new: impl Fn(Elsewhere) -> S) {
    let store = new(Box::new(nobody));
    let made = [
        add("amy-north", "Amy North"),
        PeopleAction::CreateTeam {
            team: band(),
            name: "The Band".into(),
            owner: key("amy-north"),
        },
    ];
    for step in made {
        store.execute(step).expect("it's allowed");
    }
    let before = store.people();
    let refusals = [
        (add("amy-north", "Amy B"), PeopleError::PersonTaken { person: key("amy-north") }),
        (add("amy-2", "Amy North"), PeopleError::NameTaken { name: "Amy North".into() }),
        (
            PeopleAction::RemovePerson { person: key("amy-north") },
            PeopleError::PersonInUse {
                person: key("amy-north"),
                by: "team `band`".into(),
            },
        ),
        (
            PeopleAction::RemoveFromTeam {
                team: band(),
                person: key("amy-north"),
            },
            PeopleError::LastOwner { team: band() },
        ),
        (
            PeopleAction::RemoveTeam { team: TeamId::new("gone") },
            PeopleError::NoSuchTeam { team: TeamId::new("gone") },
        ),
    ];
    for (action, why) in refusals {
        assert_eq!(store.execute(action), Err(why));
    }
    assert_eq!(store.people(), before);
}

/// A person something else names (a setlist's lineup, which this store
/// doesn't read) isn't removed from under it.
pub fn it_keeps_someone_named_elsewhere<S: PeopleStore>(new: impl Fn(Elsewhere) -> S) {
    let store = new(Box::new(|person: &PersonKey| {
        (person.0 == "amy-north").then(|| "setlist `sunday`".into())
    }));
    store.execute(add("amy-north", "Amy North")).expect("it's added");
    store.execute(add("lee-cho", "Lee Cho")).expect("it's added");
    assert_eq!(
        store.execute(PeopleAction::RemovePerson { person: key("amy-north") }),
        Err(PeopleError::PersonInUse {
            person: key("amy-north"),
            by: "setlist `sunday`".into()
        })
    );
    store
        .execute(PeopleAction::RemovePerson { person: key("lee-cho") })
        .expect("nothing names Lee");
    assert!(store.people().person(&key("amy-north")).is_some());
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The people store's promises (`people-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn it_keeps_what_the_rule_decides() {
                $crate::it_keeps_what_the_rule_decides($new);
            }

            #[test]
            fn it_refuses_what_the_rule_refuses() {
                $crate::it_refuses_what_the_rule_refuses($new);
            }

            #[test]
            fn it_keeps_someone_named_elsewhere() {
                $crate::it_keeps_someone_named_elsewhere($new);
            }
        }
    };
}
