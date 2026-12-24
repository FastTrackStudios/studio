//! Written deterministically, read back to exactly what was written,
//! refused with the line and column of what's wrong.

use proptest::prelude::*;

use super::*;

const LEE: &str = r##"// A person: Studio reads and writes it.
version 2
key lee-cho
name "Lee Cho"
seats (guitar sax)
contact "555 0100"
colour #22aa88
account "usr_4821"
notes "Brings her own pedalboard"
"##;

const TECH: &str = r#"// A team: Studio reads and writes it. People are named by their key.
version 2
id tech
name "Tech crew"
org the-band
people ({person tess-vale, access owner} {person kim-ode, access planner} ollie-sand {person max-ruiz, access guest})
notes "Call at 17:00"
"#;

fn lee() -> Person {
    Person {
        seats: vec![SeatId::new("guitar"), SeatId::new("sax")],
        contact: "555 0100".into(),
        colour: Some(0x22aa88),
        notes: "Brings her own pedalboard".into(),
        account: Some("usr_4821".into()),
        ..Person::named("lee-cho", "Lee Cho")
    }
}

fn tech() -> Team {
    let on = |person: &str, access| Member {
        person: PersonKey::new(person),
        access,
    };
    Team {
        id: TeamId::new("tech"),
        name: "Tech crew".into(),
        people: vec![
            on("tess-vale", Access::Owner),
            on("kim-ode", Access::Planner),
            on("ollie-sand", Access::Member),
            on("max-ruiz", Access::Guest),
        ],
        notes: "Call at 17:00".into(),
        org: Some(OrgId::new("the-band")),
    }
}

#[test]
fn a_person_and_a_team_are_written_as_these_texts_and_read_back() {
    assert_eq!(person_to_text(&lee()), LEE);
    assert_eq!(person_from_text(LEE), Ok(lee()));
    assert_eq!(team_to_text(&tech()), TECH);
    assert_eq!(team_from_text(TECH), Ok(tech()));
}

/// The files of Studios from before accounts and access.
#[test]
fn a_file_from_before_reads_and_is_written_as_it_was() {
    let roster = "// A team: Studio reads and writes it. People are named by their key.\nversion 2\nid tech\nname \"Tech\"\npeople (tess-vale ollie-sand)\n";
    let team = team_from_text(roster).expect("a roster");
    assert!(team.people.iter().all(|member| member.access == Access::Member) && team.org.is_none());
    assert_eq!(team_to_text(&team), roster);
    let person = "// A person: Studio reads and writes it.\nversion 2\nkey amy\nname \"Amy\"\n";
    assert_eq!(person_from_text(person), Ok(Person::named("amy", "Amy")));
    assert_eq!(person_to_text(&Person::named("amy", "Amy")), person);
    assert_eq!(
        person_from_text(&person.replace("version 2", "version 1")),
        Ok(Person::named("amy", "Amy"))
    );
}

#[test]
fn what_is_wrong_is_refused_where_it_is() {
    let person = |text: &str| person_from_text(text).expect_err("it's refused");
    let team = |text: &str| team_from_text(text).expect_err("it's refused");
    let at = |why: TextError| (why.line, why.column, why.problem);
    assert_eq!(
        at(person("version 3\nkey a\nname A\n")),
        (1, 9, Problem::Version { found: "3".into() })
    );
    assert_eq!(at(person("version 2\nname A\n")).2, Problem::Missing { field: "key" });
    assert_eq!(
        at(person("version 2\nkey a\nname A\nphone 5\n")),
        (4, 1, Problem::UnknownField { name: "phone".into() })
    );
    assert!(matches!(person("version 2\nkey a\nname {").problem, Problem::Syntax { .. }));
    let kazoo = at(person("version 2\nkey a\nname A\nseats (kazoo)\n"));
    assert!(matches!(kazoo, (2, 5, Problem::Refused { .. })), "{kazoo:?}");
    let red = at(person("version 2\nkey a\nname A\ncolour red\n"));
    assert!(matches!(red, (4, 8, Problem::Expected { .. })), "{red:?}");
    let boss = at(team("version 2\nid t\nname T\npeople ({person a, access boss})\n"));
    let what = "what they may do (owner, planner, member, guest)";
    assert_eq!(
        boss,
        (
            4,
            27,
            Problem::Expected {
                what,
                found: "boss".into()
            }
        )
    );
    let twice = at(team("version 2\nid t\nname T\npeople (a {person a, access owner})\n"));
    assert!(matches!(twice, (2, 4, Problem::Refused { .. })), "{twice:?}");
}

/// A seat that plays something is an instrument `music-catalog` knows
/// (so it has a colour); one that plays nothing says so.
#[test]
fn every_seat_that_plays_is_in_the_instrument_catalogue() {
    use people::Family;
    for seat in people::seats() {
        let plays = !matches!(seat.family, Family::Tech | Family::Direction | Family::Other);
        assert!(!plays || seat.instrument.is_some(), "{} plays, and names no instrument", seat.id);
        if let Some(instrument) = &seat.instrument {
            assert!(
                music_catalog::lookup::color_for_name(instrument).is_some(),
                "{}: the catalogue has no `{instrument}`",
                seat.id
            );
        }
    }
}

fn words() -> impl Strategy<Value = String> {
    // Any text a person might type: quotes, escapes, unicode, numbers.
    prop_oneof![
        "[a-zA-Z0-9 ]{1,12}x",
        "[a-z\"\\\\é♯\\n\\t ]{1,8}x",
        Just("1999".to_string()),
        Just("true".to_string())
    ]
}

fn keys() -> impl Strategy<Value = String> {
    prop_oneof!["[a-zA-Z0-9_-]{1,20}", Just("true".to_string()), Just("12".to_string())]
}

fn persons() -> impl Strategy<Value = Person> {
    let seats = proptest::sample::subsequence(people::seats(), 0..4);
    let some_words = || proptest::option::of(words());
    let colour = proptest::option::of(0u32..=0xff_ffff);
    (keys(), words(), seats, some_words(), colour, some_words(), some_words()).prop_map(
        |(key, name, seats, contact, colour, notes, account)| Person {
            key: PersonKey(key),
            name,
            seats: seats.into_iter().map(|seat| seat.id).collect(),
            contact: contact.unwrap_or_default(),
            colour,
            notes: notes.unwrap_or_default(),
            account,
        },
    )
}

fn teams() -> impl Strategy<Value = Team> {
    let access = proptest::sample::select(vec![Access::Guest, Access::Member, Access::Planner, Access::Owner]);
    let on = proptest::collection::btree_map(keys(), access, 0..5);
    let member = |(person, access)| Member {
        person: PersonKey(person),
        access,
    };
    (keys(), words(), on, proptest::option::of(words()), proptest::option::of(keys())).prop_map(move |(id, name, on, notes, org)| Team {
        id: TeamId(id),
        name,
        people: on.into_iter().map(member).collect(),
        notes: notes.unwrap_or_default(),
        org: org.map(OrgId),
    })
}

proptest! {
    #[test]
    fn any_person_reads_back_as_written(person in persons()) {
        let text = person_to_text(&person);
        prop_assert_eq!(person_from_text(&text).map_err(|why| format!("{why}\n{text}")), Ok(person));
    }

    #[test]
    fn any_team_reads_back_as_written(team in teams()) {
        let text = team_to_text(&team);
        prop_assert_eq!(team_from_text(&text).map_err(|why| format!("{why}\n{text}")), Ok(team));
    }
}
