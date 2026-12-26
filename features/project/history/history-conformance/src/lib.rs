//! The history contract's promises, as tests any [`HistoryStore`] runs:
//!
//! ```ignore
//! history_conformance::suite!(<make one>); // -> impl HistoryStore, nothing recorded yet
//! ```
//!
//! They read the history only: what a restore does to the document is the
//! implementation's own test (`session-history`'s).

use history::{
    By, HistoryAction, HistoryAnswer, HistoryError, HistoryQuery, HistoryStore, Moment, NewStep, RestoreTo, Revision, UNFINISHED, When,
};

fn step(label: &str, person: u64, when: i64) -> NewStep {
    NewStep {
        by: By { person, device: 1 },
        action: Some(format!("test.{label}")),
        label: label.into(),
        when: When(when),
        ..NewStep::default()
    }
}

fn changes(store: &impl HistoryStore, since: u64) -> history::Changes {
    match store.answer(HistoryQuery::ListChanges {
        since: Revision(since),
        offset: 0,
        limit: None,
    }) {
        HistoryAnswer::Changes(changes) => changes,
        HistoryAnswer::History(_) => panic!("changes were asked for"),
    }
}

/// Each step kept moves the history on by one revision, and is listed
/// with who made it and with which action, oldest first.
pub fn steps_are_kept_with_who_made_them<S: HistoryStore>(new: impl Fn() -> S) {
    let store = new();
    let first = store.record(step("one", 2, 100));
    let second = store.record(step("two", 3, 101));
    assert_eq!(second.0, first.0 + 1);
    let changes = changes(&store, 0);
    assert_eq!(changes.revision, second);
    let made: Vec<(&str, u64)> = changes.changes.iter().map(|s| (s.label.as_str(), s.by.person)).collect();
    assert_eq!(made, [("one", 2), ("two", 3)]);
    assert_eq!(changes.changes[1].action.as_deref(), Some("test.two"));
}

/// A mark names where the history is; going back to it is one new step,
/// the history before it left as it was.
pub fn a_restore_is_a_new_step_and_rewrites_nothing<S: HistoryStore>(new: impl Fn() -> S) {
    let store = new();
    store.record(step("before", 1, 100));
    store
        .apply(HistoryAction::MarkHistory { name: "Here".into() }, By::default(), When(101))
        .expect("a mark");
    store.record(step("after", 1, 102));
    let at = store
        .apply(
            HistoryAction::RestoreHistory {
                to: RestoreTo::Mark { name: "Here".into() },
            },
            By { person: 4, device: 1 },
            When(103),
        )
        .expect("a restore to a mark");
    let changes = changes(&store, 0);
    assert_eq!(changes.changes.len(), 3, "every step still there, and the restore after them");
    let restore = changes.changes.last().unwrap();
    assert_eq!((restore.revision, restore.by.person), (at, 4));
    assert_eq!(restore.restored, Some(RestoreTo::Mark { name: "Here".into() }));
    let HistoryAnswer::History(moments) = store.answer(HistoryQuery::ListHistory { offset: 0, limit: None }) else {
        panic!("the history was asked for")
    };
    assert!(
        moments
            .moments
            .iter()
            .any(|m| matches!(m, Moment::Mark { name, .. } if name == "Here"))
    );
}

/// Steps recorded while a named step is open join it.
pub fn a_named_step_gathers_what_is_recorded_while_it_is_open<S: HistoryStore>(new: impl Fn() -> S) {
    let store = new();
    let open = HistoryAction::BeginHistoryStep {
        name: "Agent: tidy".into(),
        timeout_s: None,
    };
    store.apply(open, By::default(), When(100)).expect("begun");
    store.record(step("a", 1, 101));
    store.record(step("b", 1, 102));
    store
        .apply(
            HistoryAction::EndHistoryStep {
                discard_if_exclusive: false,
                name: "Agent: tidy".into(),
                unfinished: false,
            },
            By::default(),
            When(103),
        )
        .expect("ended");
    store.record(step("c", 1, 104));
    let named: Vec<Option<&str>> = changes(&store, 0)
        .changes
        .iter()
        .map(|s| s.named.as_deref().map(|_| "n"))
        .collect::<Vec<_>>();
    assert_eq!(named, [Some("n"), Some("n"), None]);
}

/// A named step nobody ended is closed once nothing has joined it for its
/// time: what comes after isn't in it.
pub fn a_step_left_open_is_closed_on_the_given_clock<S: HistoryStore>(new: impl Fn() -> S) {
    let store = new();
    let open = HistoryAction::BeginHistoryStep {
        name: "Agent: tidy".into(),
        timeout_s: Some(10.0),
    };
    store.apply(open, By::default(), When(100)).expect("begun");
    store.record(step("a", 1, 108));
    assert!(!store.close_abandoned(When(118)), "each step in it gives it its time again");
    assert!(store.close_abandoned(When(119)));
    assert!(!store.close_abandoned(When(500)), "once");
    store.record(step("b", 1, 119));
    let named: Vec<Option<String>> = changes(&store, 0).changes.iter().map(|s| s.named.clone()).collect();
    assert_eq!(named, [Some(format!("Agent: tidy{UNFINISHED}")), None]);
}

/// What the rules refuse is refused, and changes nothing.
pub fn what_the_rules_refuse_is_refused<S: HistoryStore>(new: impl Fn() -> S) {
    let store = new();
    store.record(step("one", 1, 100));
    let mark = || HistoryAction::MarkHistory { name: "Here".into() };
    store.apply(mark(), By::default(), When(101)).unwrap();
    assert_eq!(
        store.apply(mark(), By::default(), When(102)),
        Err(HistoryError::MarkExists { name: "Here".into() })
    );
    let nowhere = HistoryAction::RestoreHistory {
        to: RestoreTo::Mark { name: "Nowhere".into() },
    };
    assert_eq!(
        store.apply(nowhere, By::default(), When(103)),
        Err(HistoryError::NoSuchMark { name: "Nowhere".into() })
    );
    let unknown = HistoryAction::RestoreHistory {
        to: RestoreTo::Step { revision: Revision(99) },
    };
    assert_eq!(
        store.apply(unknown, By::default(), When(103)),
        Err(HistoryError::NoSuchStep { revision: Revision(99) })
    );
    assert_eq!(
        store.apply(
            HistoryAction::EndHistoryStep {
                discard_if_exclusive: false,
                name: "x".into(),
                unfinished: false
            },
            By::default(),
            When(104)
        ),
        Err(HistoryError::NoOpenStep { name: "x".into() })
    );
    assert_eq!(changes(&store, 0).changes.len(), 1, "nothing refused was recorded");
}

/// Each promise is a test in the crate that calls this.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The history contract's promises (`history-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn steps_are_kept_with_who_made_them() {
                $crate::steps_are_kept_with_who_made_them($new);
            }

            #[test]
            fn a_restore_is_a_new_step_and_rewrites_nothing() {
                $crate::a_restore_is_a_new_step_and_rewrites_nothing($new);
            }

            #[test]
            fn a_named_step_gathers_what_is_recorded_while_it_is_open() {
                $crate::a_named_step_gathers_what_is_recorded_while_it_is_open($new);
            }

            #[test]
            fn a_step_left_open_is_closed_on_the_given_clock() {
                $crate::a_step_left_open_is_closed_on_the_given_clock($new);
            }

            #[test]
            fn what_the_rules_refuse_is_refused() {
                $crate::what_the_rules_refuse_is_refused($new);
            }
        }
    };
}
