extern crate std;
use std::{string::ToString, vec, vec::Vec};

use super::{HistoryAction::*, *};

const ME: By = By { person: 1, device: 10 };
const AGENT: By = By { person: 7, device: 10 };

fn step(by: By, label: &str, when: i64) -> NewStep {
    NewStep {
        by,
        action: Some("mixer.set_volume".to_string()),
        label: label.to_string(),
        kind: ChangeKind::Mix,
        track: Some(2),
        fields: vec!["volume_db".to_string()],
        when: When(when),
        ..NewStep::default()
    }
}

/// Three steps (revisions 1 to 3) and a mark "Rough" at 2.
fn song() -> History {
    let history = History::default().record(step(ME, "Volume", 100)).record(step(ME, "Pan", 110));
    let history = history.apply(&MarkHistory { name: "Rough".to_string() }, ME, When(115)).unwrap();
    history.record(step(AGENT, "Mute", 120))
}

fn revisions(steps: &[Step]) -> Vec<u64> {
    steps.iter().map(|step| step.revision.0).collect()
}

#[test]
fn record_moves_the_revision_on_by_one() {
    let history = song();
    assert_eq!((history.revision(), revisions(history.steps())), (Revision(3), vec![1, 2, 3]));
    assert_eq!(history.step(Revision(3)).unwrap().by, AGENT);
    assert_eq!(history.mark("Rough").unwrap().at, Revision(2));
}

#[test]
fn begin_history_step_gathers_every_step_until_it_ends() {
    let history = song()
        .apply(
            &BeginHistoryStep {
                name: "Agent: tighten snare".to_string(),
                timeout_s: None,
            },
            AGENT,
            When(130),
        )
        .unwrap();
    assert_eq!(history.open_step().unwrap().timeout_s, STEP_TIMEOUT_S);
    let history = history.record(step(AGENT, "Nudge", 131)).record(step(ME, "Fader", 132));
    let ended = history
        .apply(
            &EndHistoryStep {
                discard_if_exclusive: false,
                unfinished: false,
                name: "Agent: tighten snare".to_string(),
            },
            AGENT,
            When(133),
        )
        .unwrap();
    assert_eq!(
        ended.steps_named("Agent: tighten snare").count(),
        2,
        "the person's step meanwhile joins it too"
    );
    assert_eq!(ended.open_step(), None);
    assert_eq!(ended.record(step(ME, "After", 140)).steps().last().unwrap().named, None);
}

#[test]
fn begin_history_step_again_changes_nothing_and_another_is_refused() {
    let begin = |name: &str| BeginHistoryStep {
        name: name.to_string(),
        timeout_s: Some(10.0),
    };
    let open = song().apply(&begin("A"), ME, When(0)).unwrap();
    assert_eq!(open.apply(&begin("A"), ME, When(5)), Ok(open.clone()));
    assert_eq!(
        open.apply(&begin("B"), ME, When(5)),
        Err(HistoryError::StepOpen { name: "A".to_string() })
    );
    assert_eq!(song().apply(&begin("  "), ME, When(0)), Err(HistoryError::NoName));
    assert!(matches!(
        song().apply(
            &BeginHistoryStep {
                name: "A".to_string(),
                timeout_s: Some(f64::NAN)
            },
            ME,
            When(0)
        ),
        Err(HistoryError::NotATimeout { .. })
    ));
}

#[test]
fn a_timeout_is_put_between_a_second_and_a_day() {
    let open = |timeout_s| {
        song()
            .apply(
                &BeginHistoryStep {
                    name: "A".to_string(),
                    timeout_s: Some(timeout_s),
                },
                ME,
                When(0),
            )
            .unwrap()
            .open_step()
            .unwrap()
            .timeout_s
    };
    assert_eq!((open(0.0), open(1e9), open(60.0)), (1.0, 86_400.0, 60.0));
}

#[test]
fn a_step_left_open_too_long_is_closed_as_the_one_step_it_is() {
    let history = song()
        .apply(
            &BeginHistoryStep {
                name: "A".to_string(),
                timeout_s: Some(10.0),
            },
            ME,
            When(200),
        )
        .unwrap()
        .record(step(ME, "In it", 205))
        // Ten seconds from the last one, not from the start.
        .record(step(ME, "In it too", 214));
    assert!(!history.is_abandoned(When(224)) && history.is_abandoned(When(225)));
    let later = history.record(step(ME, "Late", 300));
    assert_eq!(later.open_step(), None);
    let named: Vec<Option<&str>> = later.steps().iter().rev().take(3).map(|step| step.named.as_deref()).collect();
    assert_eq!(named, [None, Some("A (unfinished)"), Some("A (unfinished)")]);
    assert_eq!(
        later.apply(
            &EndHistoryStep {
                discard_if_exclusive: false,
                name: "A".to_string(),
                unfinished: false
            },
            ME,
            When(301)
        ),
        Err(HistoryError::NoOpenStep { name: "A".to_string() })
    );
}

#[test]
fn a_step_ended_unfinished_says_so_and_leaves_an_earlier_one_of_its_name() {
    let once = |history: History, at: i64, unfinished: bool| {
        history
            .apply(
                &BeginHistoryStep {
                    name: "A".to_string(),
                    timeout_s: None,
                },
                ME,
                When(at),
            )
            .unwrap()
            .record(step(ME, "In it", at))
            .apply(
                &EndHistoryStep {
                    discard_if_exclusive: false,
                    name: "A".to_string(),
                    unfinished,
                },
                ME,
                When(at),
            )
            .unwrap()
    };
    let between = once(song(), 200, false).record(step(ME, "Alone", 201));
    let history = once(between, 202, true);
    let named: Vec<Option<&str>> = history.steps().iter().rev().take(3).map(|step| step.named.as_deref()).collect();
    assert_eq!(named, [Some("A (unfinished)"), None, Some("A")]);
}

#[test]
fn end_history_step_is_refused_with_none_of_that_name_open() {
    assert_eq!(
        song().apply(
            &EndHistoryStep {
                discard_if_exclusive: false,
                name: "A".to_string(),
                unfinished: false
            },
            ME,
            When(0)
        ),
        Err(HistoryError::NoOpenStep { name: "A".to_string() })
    );
}

#[test]
fn mark_history_names_where_the_document_is_and_refuses_a_taken_name() {
    let marked = song().apply(&MarkHistory { name: "Mix A".to_string() }, ME, When(200)).unwrap();
    assert_eq!(marked.mark("Mix A").unwrap().at, Revision(3));
    assert_eq!(
        song().apply(&MarkHistory { name: "Rough".to_string() }, ME, When(0)),
        Err(HistoryError::MarkExists { name: "Rough".to_string() })
    );
    assert_eq!(
        song().apply(&MarkHistory { name: String::new() }, ME, When(0)),
        Err(HistoryError::NoName)
    );
}

#[test]
fn remove_history_mark() {
    let removed = song().apply(&RemoveHistoryMark { name: "Rough".to_string() }, ME, When(0)).unwrap();
    assert!(removed.marks().is_empty());
    assert_eq!(removed.steps(), song().steps());
    assert_eq!(
        song().apply(&RemoveHistoryMark { name: "X".to_string() }, ME, When(0)),
        Err(HistoryError::NoSuchMark { name: "X".to_string() })
    );
}

#[test]
fn restore_history_is_a_new_step_and_rewrites_nothing() {
    let to = RestoreTo::Step { revision: Revision(1) };
    let restored = song().apply(&RestoreHistory { to: to.clone() }, ME, When(200)).unwrap();
    assert_eq!(revisions(restored.steps()), [1, 2, 3, 4]);
    let last = restored.steps().last().unwrap();
    assert_eq!(
        (last.kind, last.restored.clone(), last.label.as_str()),
        (ChangeKind::Undo, Some(to), "Back to step 1: Volume")
    );
    let by_mark = song()
        .apply(
            &RestoreHistory {
                to: RestoreTo::Mark { name: "Rough".to_string() },
            },
            ME,
            When(200),
        )
        .unwrap();
    assert_eq!(by_mark.steps().last().unwrap().label, "Back to Rough");
}

#[test]
fn restore_history_is_refused_for_what_isnt_there_or_cant_be_gone_back_to() {
    let restore = |to| song().apply(&RestoreHistory { to }, ME, When(0));
    assert_eq!(
        restore(RestoreTo::Step { revision: Revision(9) }),
        Err(HistoryError::NoSuchStep { revision: Revision(9) })
    );
    assert_eq!(
        restore(RestoreTo::Mark { name: "Nope".to_string() }),
        Err(HistoryError::NoSuchMark { name: "Nope".to_string() })
    );
    let mut steps = song().steps().to_vec();
    steps[0].restorable = false;
    let joined = History::from_parts(steps, [], None, Revision(0));
    assert_eq!(
        joined.apply(
            &RestoreHistory {
                to: RestoreTo::Step { revision: Revision(1) }
            },
            ME,
            When(0)
        ),
        Err(HistoryError::NotRestorable { revision: Revision(1) })
    );
}

#[test]
fn a_call_runs_only_at_the_revision_it_read() {
    let history = song();
    assert_eq!(history.check_revision(Revision(3)), Ok(()));
    assert_eq!(
        history.check_revision(Revision(1)),
        Err(HistoryError::Stale {
            want: Revision(1),
            now: Revision(3),
            edits: 2
        })
    );
    assert_eq!(
        history.check_revision(Revision(8)),
        Err(HistoryError::Ahead {
            want: Revision(8),
            now: Revision(3)
        })
    );
}

#[test]
fn admit_checks_the_revision_and_opens_the_step_a_call_names() {
    let guard = RunGuard {
        if_revision: Some(Revision(3)),
        step: Some("Agent: level".to_string()),
    };
    let admitted = song().admit(&guard, When(200)).unwrap();
    assert_eq!(admitted.open_step().unwrap().name, "Agent: level");
    assert_eq!(admitted.admit(&guard, When(201)), Ok(admitted.clone()), "the next call joins it");
    let stale = RunGuard {
        if_revision: Some(Revision(2)),
        step: None,
    };
    assert!(matches!(song().admit(&stale, When(0)), Err(HistoryError::Stale { .. })));
    let other = RunGuard {
        if_revision: None,
        step: Some("Other".to_string()),
    };
    assert_eq!(
        admitted.admit(&other, When(201)),
        Err(HistoryError::StepOpen {
            name: "Agent: level".to_string()
        })
    );
}

#[test]
fn list_history_is_newest_first_with_a_mark_before_the_step_it_names() {
    let HistoryAnswer::History(page) = song().answer(&HistoryQuery::ListHistory { offset: 0, limit: None }) else {
        panic!("a history page")
    };
    let order: Vec<String> = page
        .moments
        .iter()
        .map(|moment| match moment {
            Moment::Step { revision, .. } => revision.0.to_string(),
            Moment::Mark { name, .. } => name.clone(),
        })
        .collect();
    assert_eq!(
        (order, page.total),
        (vec!["3".to_string(), "Rough".to_string(), "2".to_string(), "1".to_string()], 4)
    );
    let HistoryAnswer::History(paged) = song().answer(&HistoryQuery::ListHistory { offset: 3, limit: Some(5) }) else {
        panic!("a history page")
    };
    assert_eq!(paged.moments.len(), 1);
}

#[test]
fn list_changes_pages_the_steps_since_a_revision() {
    let answer = song().answer(&HistoryQuery::ListChanges {
        since: Revision(1),
        offset: 0,
        limit: Some(1),
    });
    let HistoryAnswer::Changes(changes) = answer else {
        panic!("a page of changes")
    };
    assert_eq!(
        (
            revisions(&changes.changes),
            changes.total,
            changes.next,
            changes.complete,
            changes.revision
        ),
        (vec![2], 2, Some(1), true, Revision(3))
    );
}

#[test]
fn a_page_of_changes_isnt_complete_once_older_steps_are_forgotten() {
    let forgot = song().forget_before(Revision(2));
    assert_eq!((revisions(forgot.steps()), forgot.revision()), (vec![3], Revision(3)));
    assert!(forgot.mark("Rough").is_some(), "marks outlive the steps in memory");
    assert!(!forgot.since(Revision(0)).1);
    assert!(forgot.since(Revision(2)).1);
    assert!(!forgot.since(Revision(9)).1, "a revision from before a restart");
    assert_eq!(History::default().forget_before(Revision(5)).revision(), Revision(0));
}

#[test]
fn from_parts_keeps_the_first_of_a_repeated_revision_or_mark_and_sorts() {
    let steps = song().steps().to_vec();
    let history = History::from_parts(
        [steps[2].clone(), steps[0].clone(), steps[1].clone(), steps[0].clone()],
        [
            Mark {
                name: "B".to_string(),
                at: Revision(3),
                when: When(0),
            },
            Mark {
                name: "A".to_string(),
                at: Revision(1),
                when: When(0),
            },
            Mark {
                name: "A".to_string(),
                at: Revision(2),
                when: When(0),
            },
        ],
        None,
        Revision(0),
    );
    assert_eq!(revisions(history.steps()), [1, 2, 3]);
    assert_eq!(history.marks().iter().map(|mark| mark.at.0).collect::<Vec<_>>(), [1, 3]);
}

#[test]
fn automatic_marks_are_the_ones_set_before_a_rewrite() {
    assert!(is_automatic("Before DRUMS_REQUANTIZE 2026-10-31 14:05"));
    assert!(is_automatic("Before QUANTIZE 2026-10-31 14:05 2"));
    assert!(!is_automatic("Before joining Sunday set"));
    assert!(!is_automatic("Mix A"));
    assert!(!is_automatic("Before quantize 2026-10-31 14:05"));
    assert!(!is_automatic("Before QUANTIZE 2026-10-31 14:05 x"));
}

#[test]
fn unique_mark_name_counts_up_past_taken_names() {
    assert_eq!(unique_mark_name("Before bar 40", &[]), "Before bar 40");
    assert_eq!(
        unique_mark_name("Before bar 40", &["Before bar 40", "Before bar 40 2"]),
        "Before bar 40 3"
    );
}

#[test]
fn as_json_an_action_names_itself_and_reads_back() {
    let action = RestoreHistory {
        to: RestoreTo::Mark { name: "Rough".to_string() },
    };
    let json = serde_json::to_string(&action).unwrap();
    assert_eq!(json, r#"{"action":"restore_history","to":{"mark":{"name":"Rough"}}}"#);
    assert_eq!(serde_json::from_str::<HistoryAction>(&json).unwrap(), action);
    let history: History = serde_json::from_value(serde_json::to_value(song()).unwrap()).unwrap();
    assert_eq!(history, song());
    assert!(action_schema().as_value().to_string().contains("begin_history_step"));
    assert!(query_schema().as_value().to_string().contains("list_changes"));
}

/// Anybody's edits join a step left open, so a busy song would keep it open
/// for ever: it ends an hour or so after it began.
#[test]
fn a_step_left_open_on_a_busy_song_is_closed_all_the_same() {
    let mut history = song()
        .apply(
            &BeginHistoryStep {
                name: "Agent: gone".to_string(),
                timeout_s: Some(300.0),
            },
            AGENT,
            When(0),
        )
        .unwrap();
    for at in (100..=3_700).step_by(100) {
        assert!(!history.is_abandoned(When(at)), "{at}");
        history = history.record(step(ME, "Mine", at));
    }
    assert!(history.is_abandoned(When(3_701)));
}

#[test]
fn before_the_first_step_is_the_song_as_it_opened() {
    let to = RestoreTo::Step { revision: Revision(0) };
    let back = song().apply(&RestoreHistory { to }, ME, When(0)).unwrap();
    assert_eq!(back.steps().last().unwrap().label, "Back to as it opened");
}
