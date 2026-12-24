//! Who a set is sent to, and what each link opens.

use crate::model::{self, Sent};
use people::PersonKey;
use setlist::{Date, Details, Lineup, Position, Setlist, SetlistId, Setlists};

fn set() -> Setlist {
    let mut acoustic = Position::held("acoustic-guitar", "lee");
    acoustic.songs = vec![setlist::EntryId(2)];
    Setlist {
        id: SetlistId("sunday".into()),
        name: "Sunday Morning".into(),
        details: Details {
            date: Some(Date {
                year: 2026,
                month: 12,
                day: 20,
            }),
            lineup: Lineup {
                positions: vec![Position::held("vocals", "amy"), Position::held("guitar", "lee"), acoustic],
                players: vec![],
            },
            ..Details::default()
        },
        entries: vec![],
    }
}

#[test]
fn each_person_once_with_all_they_play_then_everyone() {
    let people = Setlists::default().with_people(
        [people::Person {
            key: PersonKey::new("amy"),
            name: "Amy North".into(),
            seats: vec![],
            contact: String::new(),
            colour: None,
            notes: String::new(),
            account: None,
        }],
        [],
    );
    let to = model::recipients(&set(), &people);
    let names: Vec<&str> = to.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Amy North", "lee", "Everyone"]);
    assert_eq!(to[1].plays, ["Guitar", "Acoustic · 1 song"]);
    assert_eq!(to[2].person, None);
}

#[test]
fn a_links_parts_are_the_set_its_songs_and_its_people_each_once() {
    let parts = model::share_parts(
        "Studio/Setlists/sunday.setlist",
        ["Studio/Songs/Know Me".to_owned(), "Studio/Songs/Know Me".to_owned()],
        ["Studio/Setlists/People/amy.person".to_owned()],
    );
    assert_eq!(
        parts,
        [
            "Studio/Setlists/sunday.setlist",
            "Studio/Songs/Know Me",
            "Studio/Setlists/People/amy.person"
        ]
    );
}

#[test]
fn the_newest_link_for_a_person_is_theirs() {
    let amy = PersonKey::new("amy");
    let sent = vec![
        Sent {
            person: Some(amy.clone()),
            url: "old".into(),
        },
        Sent {
            person: None,
            url: "band".into(),
        },
        Sent {
            person: Some(amy.clone()),
            url: "new".into(),
        },
    ];
    assert_eq!(model::link_for(&sent, Some(&amy)), Some("new"));
    assert_eq!(model::link_for(&sent, None), Some("band"));
    assert_eq!(model::link_for(&sent, Some(&PersonKey::new("lee"))), None);
}

#[test]
fn a_link_is_the_apps_share_route_and_the_message_names_the_set() {
    let url = model::link_url("https://app.fasttrackstudio.app/", "my org", "t0k");
    assert_eq!(url, "https://app.fasttrackstudio.app/s/my%20org/t0k");
    let text = model::message(&set(), "Amy North", &url);
    assert!(text.starts_with("Hi Amy, here's Sunday Morning on 2026-12-20"));
    assert!(text.ends_with(&url));
    assert_eq!(model::setlist_doc(&SetlistId("sunday".into())), "studio:setlist:sunday");
}
