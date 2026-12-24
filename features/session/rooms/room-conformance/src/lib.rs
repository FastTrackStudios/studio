//! The room contract's promises for a [`RoomStore`], as tests every store
//! runs: each action does what [`Rooms::apply`] says and is kept, a
//! refused one changes nothing, and a store opened again on the same place
//! holds what the last one kept.
//!
//! A store is checked through a [`Rig`]: a way to make one, and to open
//! another on the same place (the fake shares its memory; a folder store
//! reads its folder again). An implementation runs them all with one line:
//!
//! ```ignore
//! room_conformance::suite!(MyRig::default);
//! ```

use room::{Live, Loaded, Opens, RoomAction, RoomError, RoomId, RoomStore, Rooms};

/// One kind of store under test.
pub trait Rig {
    type Store: RoomStore;

    /// A new store, with no rooms.
    fn store(&mut self) -> Self::Store;

    /// Another store on the same place as the last one made.
    fn reopen(&mut self) -> Self::Store;
}

fn id(text: &str) -> RoomId {
    RoomId::parse(text).expect("an id")
}

fn live(leader: &str, endpoint: &str) -> Live {
    Live {
        leader: leader.into(),
        endpoint: endpoint.into(),
        addrs: vec!["127.0.0.1:4100".into()],
        relays: Vec::new(),
    }
}

fn create(room: &str) -> RoomAction {
    RoomAction::CreateRoom {
        id: id(room),
        name: "Sunday band".into(),
        org: "grace".into(),
    }
}

/// Run `script` on the store and on the rule side by side.
fn alongside<S: RoomStore>(store: &S, script: &[RoomAction]) -> Rooms {
    let mut rule = store.rooms();
    for (n, action) in script.iter().enumerate() {
        let expected = rule.apply(action);
        assert_eq!(store.execute(action.clone()), expected.clone().map(drop), "step {n}: {action:?}");
        if let Ok(next) = expected {
            rule = next;
        }
        assert_eq!(store.rooms(), rule, "step {n}: the rooms after {action:?}");
    }
    rule
}

/// A room made, led, loaded into, left: as the rule says, and what it
/// opens to follows.
pub fn a_room_is_made_led_loaded_and_left_by_the_rule<R: Rig>(mut rig: R) {
    let store = rig.store();
    let room = id("sunday-band-x7k2");
    let rooms = alongside(
        &store,
        &[
            create("sunday-band-x7k2"),
            RoomAction::LoadIntoRoom {
                room: room.clone(),
                endpoint: "cody".into(),
                loaded: Loaded::of_path("Setlists/Sunday.setlist", "Sunday"),
            },
            RoomAction::LeadRoom {
                room: room.clone(),
                live: live("Cody", "cody"),
                take: false,
            },
            RoomAction::LoadIntoRoom {
                room: room.clone(),
                endpoint: "cody".into(),
                loaded: Loaded::of_path("Setlists/Sunday.setlist", "Sunday"),
            },
            RoomAction::LeadRoom {
                room: room.clone(),
                live: live("Carter", "carter"),
                take: false,
            },
            RoomAction::LeadRoom {
                room: room.clone(),
                live: live("Carter", "carter"),
                take: true,
            },
            RoomAction::StopLeadingRoom {
                room: room.clone(),
                endpoint: "cody".into(),
            },
            RoomAction::StopLeadingRoom {
                room: room.clone(),
                endpoint: "carter".into(),
            },
        ],
    );
    let kept = rooms.room(&room).expect("the room");
    assert!(
        matches!(kept.opens(), Opens::Practice(loaded) if loaded.title == "Sunday"),
        "nobody leads: its setlist to practise"
    );
}

/// Guests are counted by the endpoint their device proved.
pub fn a_guest_coming_again_is_one_more_visit<R: Rig>(mut rig: R) {
    let store = rig.store();
    let room = id("practice-room");
    alongside(
        &store,
        &[
            create("practice-room"),
            RoomAction::GuestCame {
                room: room.clone(),
                guest: "a1b2c3d4e5".into(),
                at_ms: 10,
            },
            RoomAction::GuestCame {
                room: room.clone(),
                guest: "a1b2c3d4e5".into(),
                at_ms: 40,
            },
            RoomAction::GuestCame {
                room: id("no-such-room"),
                guest: "x".into(),
                at_ms: 1,
            },
        ],
    );
    let guests = store.rooms().room(&room).expect("the room").guests.clone();
    assert_eq!(
        (guests.len(), guests[0].visits, guests[0].first_ms, guests[0].last_ms),
        (1, 2, 10, 40)
    );
}

/// A refused action changes nothing.
pub fn a_refused_action_changes_nothing<R: Rig>(mut rig: R) {
    let store = rig.store();
    store.execute(create("sunday-band")).expect("made");
    let before = store.rooms();
    assert_eq!(
        store.execute(create("sunday-band")),
        Err(RoomError::RoomExists { room: id("sunday-band") })
    );
    let nameless = RoomAction::CreateRoom {
        id: id("other"),
        name: " ".into(),
        org: "grace".into(),
    };
    assert!(matches!(store.execute(nameless), Err(RoomError::Missing { .. })));
    assert_eq!(store.rooms(), before);
}

/// What a store kept, another opened on the same place holds.
pub fn what_was_kept_is_there_when_opened_again<R: Rig>(mut rig: R) {
    let store = rig.store();
    let room = id("sunday-band");
    store.execute(create("sunday-band")).expect("made");
    store
        .execute(RoomAction::LeadRoom {
            room: room.clone(),
            live: live("Cody", "cody"),
            take: false,
        })
        .expect("led");
    store
        .execute(RoomAction::GuestCame {
            room: room.clone(),
            guest: "e1".into(),
            at_ms: 5,
        })
        .expect("a guest");
    let kept = store.rooms();
    let again = rig.reopen();
    assert_eq!(again.rooms(), kept);
    assert!(again.problems().is_empty(), "{:?}", again.problems());
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it a way to make a rig: `Fn() -> impl Rig`.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The room contract's promises for a store (`room-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn a_room_is_made_led_loaded_and_left_by_the_rule() {
                $crate::a_room_is_made_led_loaded_and_left_by_the_rule(($new)());
            }

            #[test]
            fn a_guest_coming_again_is_one_more_visit() {
                $crate::a_guest_coming_again_is_one_more_visit(($new)());
            }

            #[test]
            fn a_refused_action_changes_nothing() {
                $crate::a_refused_action_changes_nothing(($new)());
            }

            #[test]
            fn what_was_kept_is_there_when_opened_again() {
                $crate::what_was_kept_is_there_when_opened_again(($new)());
            }
        }
    };
}
