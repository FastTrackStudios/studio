extern crate std;

use alloc::{string::ToString, vec, vec::Vec};

use super::*;

fn by() -> Author {
    Author::LOCAL
}

fn names(applied: &[Applied]) -> Vec<(u64, &str)> {
    applied.iter().map(|a| (a.revision, a.name.as_str())).collect()
}

#[test]
fn each_step_is_the_next_revision_and_a_follower_reads_what_came_after() {
    let log = ChangeLog::default();
    assert_eq!(log.revision(), 1);
    let (log, first) = log.record(
        by(),
        ["track.add_track".to_string(), "mixer.set_volume".to_string()],
        Some("batch".into()),
    );
    assert_eq!(
        names(&first),
        [(1, "track.add_track"), (1, "mixer.set_volume")],
        "one step, one revision"
    );
    let (log, _) = log.record(by(), ["track.rename_track".to_string()], None);
    let (same, nothing) = log.record(by(), Vec::<alloc::string::String>::new(), None);
    assert!(nothing.is_empty() && same == log, "a step that ran nothing is no step");
    assert_eq!(log.revision(), 3);
    let after = log.since(Some(2));
    assert_eq!(
        (names(&after.actions), after.next, after.lost),
        (vec![(2, "track.rename_track")], 3, false)
    );
    assert_eq!(
        log.since(None),
        Happened {
            next: 3,
            actions: vec![],
            lost: false
        },
        "starting now"
    );
    assert_eq!(log.since(Some(1)).actions.len(), 3);
    assert_eq!(log.since(Some(1)).actions[0].label.as_deref(), Some("batch"));
}

#[test]
fn a_follower_that_fell_behind_or_asks_from_after_a_restart_is_told_it_lost_some() {
    let log = (0..5).fold(ChangeLog::new(3), |log, n| log.record(by(), [alloc::format!("track.n{n}")], None).0);
    let behind = log.since(Some(1));
    assert!(behind.lost, "revisions 1 and 2 aren't kept");
    assert_eq!(names(&behind.actions), [(3, "track.n2"), (4, "track.n3"), (5, "track.n4")]);
    assert!(!log.since(Some(3)).lost);
    assert!(log.since(Some(99)).lost, "a revision there never was: a restart");
}

#[test]
fn the_read_is_named_changes_since() {
    let read: WatchQuery = serde_json::from_str(r#"{"action": "changes_since", "since": 4}"#).unwrap();
    assert_eq!(read, WatchQuery::ChangesSince { since: Some(4) });
}
