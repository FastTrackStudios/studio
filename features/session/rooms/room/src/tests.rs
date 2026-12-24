extern crate std;
use std::{string::ToString, vec};

use super::{RoomAction::*, *};

fn id(text: &str) -> RoomId {
    RoomId::parse(text).unwrap()
}

fn live(endpoint: &str) -> Live {
    Live {
        leader: "Cody".to_string(),
        endpoint: endpoint.to_string(),
        addrs: vec!["192.168.1.4:7000".to_string()],
        relays: vec![],
    }
}

/// One room, `band`, of `grace`, nobody leading.
fn rooms() -> Rooms {
    Rooms::default()
        .apply(&CreateRoom {
            id: id("band"),
            name: " Sunday band ".to_string(),
            org: "grace".to_string(),
        })
        .unwrap()
}

fn led() -> Rooms {
    rooms()
        .apply(&LeadRoom {
            room: id("band"),
            live: live("a"),
            take: false,
        })
        .unwrap()
}

#[test]
fn ids_and_links() {
    assert_eq!(RoomId::from_name("Sunday Band!", "X7K2").unwrap().as_str(), "sunday-band-x7k2");
    assert!(RoomId::parse("Band").is_err() && RoomId::parse("").is_err());
    assert_eq!(link_of(&id("band")), "https://fasttrackstudio.app/join/band");
    for link in [
        "https://fasttrackstudio.app/join/band/",
        "fasttrackstudio.app/join/band",
        "fasttrackstudio://join/band",
        " band ",
    ] {
        assert_eq!(parse_link(link), Ok(id("band")), "{link}");
    }
    assert!(matches!(
        parse_link("https://example.com/join/band"),
        Err(RoomError::NotALink { .. })
    ));
    assert!(serde_json::from_str::<RoomId>(r#""Not A Room""#).is_err());
}

#[test]
fn create_room() {
    let room = rooms().room(&id("band")).cloned().unwrap();
    assert_eq!(
        (room.name.as_str(), room.org.as_str(), room.opens()),
        ("Sunday band", "grace", Opens::Nothing)
    );
    assert_eq!(rooms().of_org("grace").count(), 1);
    assert_eq!(
        rooms().apply(&CreateRoom {
            id: id("band"),
            name: "x".to_string(),
            org: "grace".to_string()
        }),
        Err(RoomError::RoomExists { room: id("band") })
    );
    assert_eq!(
        Rooms::default().apply(&CreateRoom {
            id: id("x"),
            name: " ".to_string(),
            org: "grace".to_string()
        }),
        Err(RoomError::Missing { what: Needs::Name })
    );
    assert_eq!(
        Rooms::default().apply(&CreateRoom {
            id: id("x"),
            name: "x".to_string(),
            org: String::new()
        }),
        Err(RoomError::Missing { what: Needs::Organization })
    );
}

#[test]
fn lead_room_has_one_leader_unless_taken() {
    let room = led().room(&id("band")).cloned().unwrap();
    assert_eq!(room.opens(), Opens::Leader(&live("a")));
    assert!(
        led()
            .apply(&LeadRoom {
                room: id("band"),
                live: live("a"),
                take: false
            })
            .is_ok(),
        "the leader leads again"
    );
    assert_eq!(
        led().apply(&LeadRoom {
            room: id("band"),
            live: live("b"),
            take: false
        }),
        Err(RoomError::LedByAnother {
            room: id("band"),
            leader: "Cody".to_string()
        })
    );
    let taken = led()
        .apply(&LeadRoom {
            room: id("band"),
            live: live("b"),
            take: true,
        })
        .unwrap();
    assert_eq!(taken.room(&id("band")).unwrap().live.as_ref().unwrap().endpoint, "b");
    assert_eq!(
        rooms().apply(&LeadRoom {
            room: id("nope"),
            live: live("a"),
            take: false
        }),
        Err(RoomError::NoSuchRoom { room: id("nope") })
    );
}

#[test]
fn load_into_room_is_the_leaders_and_becomes_its_setlist() {
    let setlist = Loaded::of_path("Setlists/Sunday.setlist", "Sunday");
    assert_eq!(setlist.kind, LoadedKind::Setlist);
    assert_eq!(Loaded::of_path("Songs/Waltz/Waltz.RPP", "").kind, LoadedKind::Session);
    let loaded = led()
        .apply(&LoadIntoRoom {
            room: id("band"),
            endpoint: "a".to_string(),
            loaded: setlist.clone(),
        })
        .unwrap();
    assert_eq!(loaded.room(&id("band")).unwrap().setlist, Some(setlist.clone()));
    assert_eq!(
        rooms().apply(&LoadIntoRoom {
            room: id("band"),
            endpoint: "a".to_string(),
            loaded: setlist.clone()
        }),
        Err(RoomError::NotLive { room: id("band") }),
        "this engine leads no room"
    );
    assert_eq!(
        led().apply(&LoadIntoRoom {
            room: id("band"),
            endpoint: "b".to_string(),
            loaded: setlist.clone()
        }),
        Err(RoomError::NotTheLeader { room: id("band") })
    );
    assert_eq!(
        led().apply(&LoadIntoRoom {
            room: id("band"),
            endpoint: "a".to_string(),
            loaded: Loaded::of_path(" ", "")
        }),
        Err(RoomError::Missing { what: Needs::Path })
    );
}

#[test]
fn stop_leading_room_leaves_its_setlist_to_practise() {
    let setlist = Loaded::of_path("Sunday.setlist", "Sunday");
    let stopped = led()
        .apply(&LoadIntoRoom {
            room: id("band"),
            endpoint: "a".to_string(),
            loaded: setlist.clone(),
        })
        .and_then(|r| {
            r.apply(&StopLeadingRoom {
                room: id("band"),
                endpoint: "a".to_string(),
            })
        })
        .unwrap();
    assert_eq!(stopped.room(&id("band")).unwrap().opens(), Opens::Practice(&setlist));
    assert_eq!(
        led().apply(&StopLeadingRoom {
            room: id("band"),
            endpoint: "b".to_string()
        }),
        Err(RoomError::NotTheLeader { room: id("band") })
    );
    assert_eq!(
        rooms().apply(&StopLeadingRoom {
            room: id("band"),
            endpoint: "a".to_string()
        }),
        Err(RoomError::NotLive { room: id("band") })
    );
}

#[test]
fn a_guest_who_comes_back_is_the_same_one() {
    let came = |rooms: Rooms, at_ms| {
        rooms
            .apply(&GuestCame {
                room: id("band"),
                guest: "f00dcafe99".to_string(),
                at_ms,
            })
            .unwrap()
    };
    let twice = came(came(led(), 100), 500);
    let guest = &twice.room(&id("band")).unwrap().guests[0];
    assert_eq!(
        (guest.name.as_str(), guest.visits, guest.first_ms, guest.last_ms),
        ("Guest f00dca", 2, 100, 500)
    );
    assert!(matches!(
        rooms().apply(&GuestCame {
            room: id("x"),
            guest: "g".to_string(),
            at_ms: 0
        }),
        Err(RoomError::NoSuchRoom { .. })
    ));
}

#[test]
fn a_room_doc_counts_loads_and_shares_only_the_current_one() {
    let doc = RoomDoc::default().load(Loaded::of_path("a.setlist", "A"));
    let share = |load| Share {
        load,
        invite: "fts-session:…".to_string(),
        addrs: vec![],
    };
    let shared = doc.share(share(1)).unwrap();
    assert_eq!((shared.joinable(1), shared.joinable(0)), (Some(&share(1)), None));
    let again = shared.load(Loaded::of_path("b.setlist", "B"));
    assert_eq!(
        (again.load, again.joinable(2)),
        (2, None),
        "the old share stays, for the old load only"
    );
    assert_eq!(again.share(share(1)), Err(RoomError::ShareOfAnOldLoad { load: 1 }));
    assert_eq!(
        RoomDoc::default().share(share(0)),
        Err(RoomError::ShareOfAnOldLoad { load: 0 }),
        "nothing loaded"
    );
}

#[test]
fn as_json() {
    let action: RoomAction =
        serde_json::from_str(r#"{"action": "lead_room", "room": "band", "live": {"leader": "Cody", "endpoint": "a"}}"#).unwrap();
    assert_eq!(
        action,
        LeadRoom {
            room: id("band"),
            live: Live {
                addrs: vec![],
                ..live("a")
            },
            take: false
        }
    );
    assert_eq!(
        serde_json::from_value::<Rooms>(serde_json::to_value(led()).unwrap()).unwrap(),
        led()
    );
    assert!(RoomError::NoSuchRoom { room: id("band") }.to_string().contains("band"));
    assert!(action_schema().as_object().is_some());
}
