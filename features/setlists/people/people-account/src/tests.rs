use account::{Me, Organisation};
use people::{Member, Team};

use super::*;

fn key(text: &str) -> PersonKey {
    PersonKey::new(text)
}

fn with_an_account(key: &str, name: &str, account: &str) -> Person {
    Person {
        account: Some(account.into()),
        ..Person::named(key, name)
    }
}

fn signed_out(name: Option<&str>) -> AccountState {
    AccountState::signed_out(Me::local(name))
}

fn signed_in(account: &str, name: &str) -> AccountState {
    let none: Vec<Organisation> = Vec::new();
    signed_out(None).signed_in(Me::account(account, name, Some("cody@example.com")), none)
}

fn run(people: &People, action: &PeopleAction) -> People {
    people.apply(action, &|_| None).unwrap_or_else(|why| panic!("{action:?}: {why}"))
}

#[test]
fn a_person_without_an_account_has_the_same_id_on_two_machines() {
    // The number itself: another build, another machine, the same.
    let amy = Person::named("amy-north", "Amy North");
    assert_eq!(person_id(&amy), PersonId(12_808_585_308_067_739_967));
    let elsewhere = Person {
        contact: "555 0100".into(),
        ..Person::named("amy-north", "Amy N.")
    };
    assert_eq!(person_id(&elsewhere), person_id(&amy), "only the key counts");
    assert_ne!(person_id(&Person::named("lee-cho", "Lee Cho")), person_id(&amy));
}

#[test]
fn a_person_with_an_account_is_who_signs_in() {
    let cody = with_an_account("cody", "Cody", "u-1");
    assert_eq!(person_id(&cody), signed_in("u-1", "Cody Wright").me.person);
    // A key that reads like an account's id isn't that account.
    assert_ne!(person_id(&Person::named("u-1", "Someone")), person_id(&cody));
}

#[test]
fn signed_out_me_is_the_configured_person() {
    let state = signed_out(Some("Cody Wright"));
    let nobody = People::default();
    let first_run = me_as_person(&state, &nobody);
    assert_eq!(first_run, Mine::New(Person::named("cody-wright", "Cody Wright")));
    let people = run(&nobody, &first_run.settle(&state).expect("I'm added"));
    let mine = me_as_person(&state, &people);
    assert_eq!((mine.known(), mine.settle(&state)), (Some(&key("cody-wright")), None));
    // Signed out again after signing in once: still me.
    let linked = People::from_parts([with_an_account("cody-wright", "Cody Wright", "u-1")], []);
    assert_eq!(me_as_person(&state, &linked), Mine::Known(key("cody-wright")));
}

#[test]
fn signed_in_me_is_whoever_has_my_account() {
    let state = signed_in("u-1", "Cody Wright");
    let people = People::from_parts(
        [with_an_account("cw", "Codeman", "u-1"), Person::named("cody-wright", "Cody Wright")],
        [],
    );
    assert_eq!(me_as_person(&state, &people), Mine::Known(key("cw")), "the account, not the name");
}

#[test]
fn a_name_alone_is_asked_about_never_taken() {
    let state = signed_in("u-1", "Cody Wright");
    let people = People::from_parts([Person::named("cody", "cody wright")], []);
    let mine = me_as_person(&state, &people);
    assert_eq!((&mine, mine.known()), (&Mine::SameName(key("cody")), None));
    let people = run(&people, &mine.settle(&state).expect("I say it's me"));
    assert_eq!(me_as_person(&state, &people), Mine::Known(key("cody")));
    // The same name with someone else's account: a newcomer, who can be added.
    let another = signed_in("u-2", "Cody Wright");
    let mine = me_as_person(&another, &people);
    let expected = Person {
        contact: "cody@example.com".into(),
        ..with_an_account("cody-wright-2", "Cody Wright (2)", "u-2")
    };
    assert_eq!(mine, Mine::New(expected));
    run(&people, &mine.settle(&another).expect("I'm added"));
}

fn member(account: &str, name: &str, role: OrgRole) -> OrgMember {
    OrgMember {
        account: account.into(),
        name: name.into(),
        email: Some(format!("{account}@example.com")),
        role,
    }
}

fn band() -> TeamId {
    TeamId::new("band")
}

/// Amy owns the band and has no account; Lee is on it with one; Tess has
/// one and isn't on it; Gus is known by his email.
fn the_band() -> People {
    let on = |person: &str, access| Member {
        person: key(person),
        access,
    };
    let team = Team {
        id: band(),
        name: "The Band".into(),
        people: vec![on("amy", Access::Owner), on("lee", Access::Owner), on("sam", Access::Guest)],
        notes: String::new(),
        org: None,
    };
    let gus = Person {
        contact: "U-Gus@example.com".into(),
        ..Person::named("gus", "Gus F.")
    };
    let people = [
        Person::named("amy", "Amy North"),
        with_an_account("lee", "Lee Cho", "u-lee"),
        with_an_account("tess", "Tess Vale", "u-tess"),
        Person::named("sam", "Sam Sub"),
        gus,
    ];
    People::from_parts(people, [team])
}

#[test]
fn an_organisations_members_are_proposed_and_accepting_them_settles_it() {
    let people = the_band();
    let members = [
        member("u-kim-1", "Kim Ode", OrgRole::Member),
        member("u-kim-2", "Kim Ode", OrgRole::Member),
        member("u-lee", "Lee Cho", OrgRole::Member),
        member("u-tess", "Tess Vale", OrgRole::Admin),
        member("u-gus", "Gus Fair", OrgRole::Member),
        member("u-amy", "Amy North", OrgRole::Owner),
    ];
    let proposals = propose(&people, &band(), &members).expect("the team is here");
    let said: Vec<(&str, Why)> = proposals.iter().map(|one| (one.person.0.as_str(), one.why)).collect();
    assert_eq!(
        said,
        [
            ("amy", Why::LooksLike),
            ("tess", Why::NotOnTeam),
            ("kim-ode", Why::New),
            ("kim-ode-2", Why::New),
            ("lee", Why::Access),
            ("gus", Why::LooksLike),
        ]
    );
    let after = proposals
        .iter()
        .flat_map(|one| &one.actions)
        .fold(people, |people, action| run(&people, action));
    let team = after.team(&band()).expect("the band");
    let access: Vec<(&str, Access)> = team.people.iter().map(|on| (on.person.0.as_str(), on.access)).collect();
    assert_eq!(
        access,
        [
            ("amy", Access::Owner),
            ("lee", Access::Member),
            ("sam", Access::Guest),
            ("tess", Access::Planner),
            ("kim-ode", Access::Member),
            ("kim-ode-2", Access::Member),
            ("gus", Access::Member),
        ],
        "Sam, with no account, is left alone"
    );
    assert_eq!(propose(&after, &band(), &members), Ok(Vec::new()), "nothing left to propose");
}

/// The team's owner is only a member of the organisation: its owner comes
/// first, so the change is never refused.
#[test]
fn an_owner_is_made_before_another_stops_being_one() {
    let people = [
        with_an_account("lee", "Lee Cho", "u-lee"),
        with_an_account("tess", "Tess Vale", "u-tess"),
    ];
    let team = Team {
        id: band(),
        name: "The Band".into(),
        people: vec![Member {
            person: key("lee"),
            access: Access::Owner,
        }],
        notes: String::new(),
        org: None,
    };
    let members = [
        member("u-lee", "Lee Cho", OrgRole::Member),
        member("u-tess", "Tess Vale", OrgRole::Owner),
    ];
    let proposals = propose(&People::from_parts(people, [team]), &band(), &members).expect("never refused");
    assert_eq!(
        proposals.iter().map(|one| one.person.0.as_str()).collect::<Vec<_>>(),
        ["tess", "lee"]
    );
}

#[test]
fn the_only_owner_stays_one_when_no_member_is() {
    let people = run(
        &the_band(),
        &PeopleAction::RemoveFromTeam {
            team: band(),
            person: key("amy"),
        },
    );
    let members = [member("u-lee", "Lee Cho", OrgRole::Member)];
    assert_eq!(propose(&people, &band(), &members), Ok(Vec::new()));
}

#[test]
fn a_team_that_isnt_here_has_no_proposals() {
    let gone = TeamId::new("gone");
    assert_eq!(propose(&the_band(), &gone, &[]), Err(PeopleError::NoSuchTeam { team: gone }));
}

#[test]
fn a_member_with_no_address_isnt_someone_else_with_none() {
    let nobody_says = |email: Option<&str>| {
        let member = OrgMember {
            email: email.map(Into::into),
            ..member("u-kim", "Kim Ode", OrgRole::Owner)
        };
        // Amy and Sam have no contact written down.
        propose(&the_band(), &band(), &[member]).expect("the team is here")
    };
    for email in [None, Some(""), Some(" ")] {
        let proposals = nobody_says(email);
        assert_eq!(
            proposals.iter().map(|one| (one.person.0.as_str(), one.why)).collect::<Vec<_>>(),
            [("kim-ode", Why::New)],
            "{email:?}"
        );
    }
}

/// Two machines' files say two people have one account: neither is taken
/// to be whose it is.
#[test]
fn an_account_two_people_have_is_nobodys_until_its_settled() {
    let both = [with_an_account("amy", "Amy", "u-1"), with_an_account("cody", "Cody Wright", "u-1")];
    let owns = Team {
        id: band(),
        name: "The Band".into(),
        people: vec![Member {
            person: key("amy"),
            access: Access::Owner,
        }],
        notes: String::new(),
        org: None,
    };
    let people = People::from_parts(both, [owns]);
    let state = signed_in("u-1", "Cody Wright");
    let mine = me_as_person(&state, &people);
    assert_eq!(mine, Mine::Unclear(vec![key("amy"), key("cody")]));
    assert_eq!((mine.known(), mine.settle(&state)), (None, None));
    assert_eq!(
        propose(&people, &band(), &[member("u-1", "Cody Wright", OrgRole::Member)]),
        Ok(Vec::new())
    );
    let off_amy = PeopleAction::LinkAccount {
        person: key("amy"),
        account: None,
    };
    assert_eq!(me_as_person(&state, &run(&people, &off_amy)), Mine::Known(key("cody")));
}
