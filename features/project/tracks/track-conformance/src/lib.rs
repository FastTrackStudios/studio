//! What every [`TrackList`] promises: it does exactly what the contract's
//! rule says, and a refused action changes nothing. Each implementation
//! runs them with `track_conformance::suite!(<a way to make an empty one>)`.

use track::{Track, TrackAction::*, TrackError, TrackId, TrackList};

fn id(n: u64) -> TrackId {
    TrackId(n)
}

/// A folder (1) holding a track (2), and a track on its own (3).
fn actions() -> Vec<track::TrackAction> {
    vec![
        AddTrack {
            track: Track::new(id(1), "Drums"),
        },
        AddTrack {
            track: Track {
                parent: Some(id(1)),
                ..Track::new(id(2), "Kick")
            },
        },
        AddTrack {
            track: Track::new(id(3), "Bass"),
        },
        RenameTrack {
            id: id(3),
            name: "Bass DI".into(),
        },
        SetHeight {
            id: id(1),
            height: Some(20),
        },
        SetHeight { id: id(3), height: None },
        MoveTrack {
            id: id(3),
            to: 0,
            parent: None,
        },
        MoveTrack {
            id: id(2),
            to: 2,
            parent: None,
        },
        RemoveTrack { id: id(1) },
    ]
}

/// Every action, applied in turn, leaves the tracks exactly as the rule says.
pub fn every_action_does_what_the_rule_says<T: TrackList>(new: impl Fn() -> T) {
    let list = new();
    assert!(list.tracks().is_empty(), "a new one has no tracks");
    for action in actions() {
        let expected = list.tracks().apply(&action).expect("each action in the list is allowed");
        assert_eq!(list.execute(action.clone()), Ok(()), "{action:?}");
        assert_eq!(list.tracks(), expected, "after {action:?}");
    }
}

/// A refused action is refused for the rule's reason, and changes nothing.
pub fn a_refused_action_changes_nothing<T: TrackList>(new: impl Fn() -> T) {
    let list = new();
    for action in actions().into_iter().take(3) {
        list.execute(action).expect("allowed");
    }
    let before = list.tracks();
    let refusals = [
        (RemoveTrack { id: id(1) }, TrackError::FolderNotEmpty { id: id(1) }),
        (
            RenameTrack {
                id: id(9),
                name: "x".into(),
            },
            TrackError::NoSuchTrack { id: id(9) },
        ),
        (
            MoveTrack {
                id: id(1),
                to: 0,
                parent: Some(id(2)),
            },
            TrackError::FolderLoop { id: id(1), parent: id(2) },
        ),
        (
            AddTrack {
                track: Track::new(id(2), "again"),
            },
            TrackError::TrackExists { id: id(2) },
        ),
        (
            SetHeight {
                id: id(1),
                height: Some(0),
            },
            TrackError::BadHeight { height: 0 },
        ),
        (
            SetHeight {
                id: id(9),
                height: Some(20),
            },
            TrackError::NoSuchTrack { id: id(9) },
        ),
    ];
    for (action, why) in refusals {
        assert_eq!(list.execute(action.clone()), Err(why), "{action:?}");
        assert_eq!(list.tracks(), before, "{action:?} changed nothing");
    }
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn() -> impl TrackList`, empty.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The tracks' promises (`track-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn every_action_does_what_the_rule_says() {
                $crate::every_action_does_what_the_rule_says($new);
            }

            #[test]
            fn a_refused_action_changes_nothing() {
                $crate::a_refused_action_changes_nothing($new);
            }
        }
    };
}
