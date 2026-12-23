//! Every action and every refusal, with plain values.

use alloc::{string::ToString, vec};

use super::*;
use crate::Member;

fn key(text: &str) -> PersonKey {
    PersonKey::new(text)
}

fn crew() -> TeamId {
    TeamId::new("crew")
}

fn nobody(_: &PersonKey) -> Option<String> {
    None
}

fn run(people: &People, action: PeopleAction) -> People {
    people.apply(&action, &nobody).unwrap_or_else(|why| panic!("{action:?}: {why}"))
}

fn refused(people: &People, action: PeopleAction) -> PeopleError {
    people.apply(&action, &nobody).expect_err("it's refused")
}

fn add(key: &str, name: &str) -> PeopleAction {
    PeopleAction::AddPerson {
        person: Person::named(key, name),
    }
}

fn access(person: &str, access: Access) -> PeopleAction {
    PeopleAction::SetAccess {
        team: crew(),
        person: key(person),
        access,
    }
}

/// Amy and Lee, and a crew Amy owns with Lee on it.
fn amys_crew() -> People {
    [
        add("amy-north", "Amy North"),
        add("lee-cho", "Lee Cho"),
        PeopleAction::CreateTeam {
            team: crew(),
            name: "Crew".into(),
            owner: key("amy-north"),
        },
        PeopleAction::AddToTeam {
            team: crew(),
            person: key("lee-cho"),
            access: Access::Member,
        },
    ]
    .into_iter()
    .fold(People::default(), |people, action| run(&people, action))
}

#[test]
fn every_action_on_a_person() {
    let people = amys_crew();
    let lee = |people: &People| people.person(&key("lee-cho")).cloned().expect("Lee");
    let people = run(
        &people,
        PeopleAction::RenamePerson {
            person: key("lee-cho"),
            name: "Lee Cho-Park".into(),
        },
    );
    assert_eq!(lee(&people).name, "Lee Cho-Park");
    let seats = vec![SeatId::new("guitar"), SeatId::new("sax")];
    let people = run(
        &people,
        PeopleAction::SetSeats {
            person: key("lee-cho"),
            seats: seats.clone(),
        },
    );
    let people = run(
        &people,
        PeopleAction::DescribePerson {
            person: key("lee-cho"),
            contact: "555 0100".into(),
            colour: Some(0x22aa88),
            notes: "Own pedalboard".into(),
        },
    );
    let people = run(
        &people,
        PeopleAction::LinkAccount {
            person: key("lee-cho"),
            account: Some("u-lee".into()),
        },
    );
    let expected = Person {
        seats,
        contact: "555 0100".into(),
        colour: Some(0x22aa88),
        notes: "Own pedalboard".into(),
        account: Some("u-lee".into()),
        ..Person::named("lee-cho", "Lee Cho-Park")
    };
    assert_eq!(lee(&people), expected, "each action changes its own fields");
    let people = run(
        &people,
        PeopleAction::LinkAccount {
            person: key("lee-cho"),
            account: None,
        },
    );
    assert_eq!(lee(&people).account, None);
    let people = run(
        &people,
        PeopleAction::RemoveFromTeam {
            team: crew(),
            person: key("lee-cho"),
        },
    );
    let people = run(&people, PeopleAction::RemovePerson { person: key("lee-cho") });
    assert_eq!(people.person(&key("lee-cho")), None);
}

#[test]
fn every_refusal_about_a_person() {
    let people = run(
        &amys_crew(),
        PeopleAction::LinkAccount {
            person: key("amy-north"),
            account: Some("u-amy".into()),
        },
    );
    let gone = || PeopleError::NoSuchPerson { person: key("gone") };
    assert_eq!(
        refused(&people, add("amy-north", "Another")),
        PeopleError::PersonTaken { person: key("amy-north") }
    );
    assert_eq!(
        refused(&people, add("amy-2", " amy NORTH ")),
        PeopleError::NameTaken { name: "Amy North".into() }
    );
    assert_eq!(refused(&people, add("sam", " ")), PeopleError::NoName);
    let rename = |person: &str, name: &str| PeopleAction::RenamePerson {
        person: key(person),
        name: name.into(),
    };
    assert_eq!(
        refused(&people, rename("lee-cho", "Amy North")),
        PeopleError::NameTaken { name: "Amy North".into() }
    );
    assert_eq!(refused(&people, rename("gone", "Sam")), gone());
    // Its own name, spelled another way, isn't taken.
    assert_eq!(
        run(&people, rename("lee-cho", "LEE CHO"))
            .person(&key("lee-cho"))
            .map(|p| p.name.as_str()),
        Some("LEE CHO")
    );
    let seats = |person: &str, seat: &str| PeopleAction::SetSeats {
        person: key(person),
        seats: vec![SeatId::new(seat)],
    };
    assert_eq!(
        refused(&people, seats("lee-cho", "kazoo")),
        PeopleError::NoSuchSeat {
            seat: SeatId::new("kazoo")
        }
    );
    assert_eq!(refused(&people, seats("gone", "bass")), gone());
    let describe = |person: &str, colour| PeopleAction::DescribePerson {
        person: key(person),
        contact: String::new(),
        colour,
        notes: String::new(),
    };
    assert_eq!(
        refused(&people, describe("lee-cho", Some(0x100_0000))),
        PeopleError::NotAColour { colour: 0x100_0000 }
    );
    assert_eq!(refused(&people, describe("gone", None)), gone());
    let link = |person: &str, account: &str| PeopleAction::LinkAccount {
        person: key(person),
        account: Some(account.into()),
    };
    assert_eq!(
        refused(&people, link("lee-cho", "u-amy")),
        PeopleError::AccountTaken { person: key("amy-north") }
    );
    assert_eq!(refused(&people, link("lee-cho", "")), PeopleError::NoAccount);
    assert_eq!(refused(&people, link("gone", "u-x")), gone());
    let remove = |person: &str| PeopleAction::RemovePerson { person: key(person) };
    assert_eq!(refused(&people, remove("gone")), gone());
    assert_eq!(
        refused(&people, remove("lee-cho")),
        PeopleError::PersonInUse {
            person: key("lee-cho"),
            by: "team `crew`".into()
        }
    );
    let people = run(&people, add("tess-vale", "Tess Vale"));
    let on_a_lineup = |person: &PersonKey| (person == &key("tess-vale")).then(|| "setlist `sunday`".to_string());
    assert_eq!(
        people.apply(&remove("tess-vale"), &on_a_lineup),
        Err(PeopleError::PersonInUse {
            person: key("tess-vale"),
            by: "setlist `sunday`".into()
        }),
        "named where People can't see"
    );
}

#[test]
fn every_action_on_a_team_and_its_refusals() {
    let people = amys_crew();
    let on = |people: &People| people.team(&crew()).cloned().expect("the crew");
    assert_eq!(
        on(&people).people,
        [
            Member {
                person: key("amy-north"),
                access: Access::Owner
            },
            key("lee-cho").into()
        ]
    );
    let people = run(&people, access("lee-cho", Access::Planner));
    assert_eq!(
        on(&people).member(&key("lee-cho")).map(|member| member.access),
        Some(Access::Planner)
    );
    let link = |org: &str| PeopleAction::LinkOrganisation {
        team: crew(),
        org: Some(OrgId::new(org)),
    };
    assert_eq!(on(&run(&people, link("the-band"))).org, Some(OrgId::new("the-band")));
    assert_eq!(refused(&people, link("the band")), PeopleError::NotAKey { key: "the band".into() });

    let create = |team: TeamId, name: &str, owner: &str| PeopleAction::CreateTeam {
        team,
        name: name.into(),
        owner: key(owner),
    };
    let gone = || PeopleError::NoSuchPerson { person: key("gone") };
    assert_eq!(
        refused(&people, create(crew(), "Again", "amy-north")),
        PeopleError::TeamTaken { team: crew() }
    );
    assert_eq!(refused(&people, create(TeamId::new("b"), "", "amy-north")), PeopleError::NoName);
    assert_eq!(refused(&people, create(TeamId::new("b"), "B", "gone")), gone());
    let join = |person: &str| PeopleAction::AddToTeam {
        team: crew(),
        person: key(person),
        access: Access::Guest,
    };
    assert_eq!(refused(&people, join("gone")), gone());
    assert_eq!(refused(&people, join("lee-cho")), PeopleError::Twice { person: key("lee-cho") });
    let not_on = PeopleError::NotOnTeam {
        team: crew(),
        person: key("gone"),
    };
    assert_eq!(refused(&people, access("gone", Access::Guest)), not_on);
    let leave = |team: TeamId| PeopleAction::RemoveFromTeam { team, person: key("gone") };
    assert_eq!(refused(&people, leave(crew())), not_on);
    let no_team = || PeopleError::NoSuchTeam { team: TeamId::new("none") };
    assert_eq!(refused(&people, leave(TeamId::new("none"))), no_team());
    assert_eq!(refused(&people, PeopleAction::RemoveTeam { team: TeamId::new("none") }), no_team());
    let without = run(&people, PeopleAction::RemoveTeam { team: crew() });
    assert_eq!((without.teams().count(), without.people().count()), (0, 2), "its people stay");
}

#[test]
fn a_team_never_loses_its_last_owner() {
    let people = amys_crew();
    let last = PeopleError::LastOwner { team: crew() };
    let amy_leaves = PeopleAction::RemoveFromTeam {
        team: crew(),
        person: key("amy-north"),
    };
    assert_eq!(refused(&people, access("amy-north", Access::Planner)), last);
    assert_eq!(refused(&people, amy_leaves.clone()), last);
    // With another owner, she may.
    let shared = run(&people, access("lee-cho", Access::Owner));
    let lees = run(&shared, amy_leaves);
    assert_eq!(refused(&lees, access("lee-cho", Access::Guest)), last);
    // A roster nobody owned (every team before access) stays free to change.
    let roster = Team {
        id: crew(),
        name: "Crew".into(),
        people: vec![key("amy-north").into(), key("lee-cho").into()],
        notes: String::new(),
        org: None,
    };
    let rosters = People::from_parts(people.people().cloned(), [roster]);
    let smaller = run(
        &rosters,
        PeopleAction::RemoveFromTeam {
            team: crew(),
            person: key("lee-cho"),
        },
    );
    assert_eq!(smaller.team(&crew()).map(|team| team.people.len()), Some(1));
}

#[test]
fn a_team_in_json_is_as_rosters_always_were_until_someone_has_access() {
    let old = r#"{"id":"crew","name":"Crew","people":["amy-north",{"person":"lee-cho","access":"planner"}]}"#;
    let team: Team = serde_json::from_str(old).expect("both ways read");
    assert_eq!(team.people[0], key("amy-north").into());
    assert_eq!(team.people[1].access, Access::Planner);
    let written = serde_json::to_value(&team).expect("it's written");
    assert_eq!(
        written["people"],
        serde_json::json!(["amy-north", {"person": "lee-cho", "access": "planner"}])
    );
}

#[test]
fn a_newcomer_is_never_refused() {
    let mut people = amys_crew();
    for (name, called, keyed) in [
        ("Amy North", "Amy North (2)", "amy-north-2"),
        ("Amy North", "Amy North (3)", "amy-north-3"),
        ("Zoë", "Zoë", "zo"),
        ("Zo", "Zo", "zo-2"),
        ("李", "李", "person"),
        ("  ", "Someone", "someone"),
    ] {
        let person = people.newcomer(name);
        assert_eq!((person.name.as_str(), person.key.0.as_str()), (called, keyed));
        people = run(&people, PeopleAction::AddPerson { person });
    }
    let long = "a".repeat(80);
    for _ in 0..2 {
        let person = people.newcomer(&long);
        people = run(&people, PeopleAction::AddPerson { person });
    }
}

#[test]
fn every_action_is_in_the_schema() {
    let schema = serde_json::to_string(&action_schema()).expect("it's JSON");
    for name in [
        "add_person",
        "rename_person",
        "set_seats",
        "describe_person",
        "link_account",
        "remove_person",
        "create_team",
        "link_organisation",
        "add_to_team",
        "set_access",
        "remove_from_team",
        "remove_team",
    ] {
        assert!(schema.contains(&alloc::format!("\"{name}\"")), "{name}");
    }
}
