use alloc::string::ToString;

use tempo_map::{TempoPoint, TimeSignature};

use super::*;

/// Two seconds a bar, and one from 8 s (bar 5).
fn tempo() -> TempoMap {
    TempoMap::from_points(120.0, TimeSignature::COMMON, [TempoPoint::new(8.0, 240.0)])
}

/// Computer 7's, three seconds into a chorus that ends at 6.
fn here(tempo: &TempoMap) -> Here<'_> {
    Here {
        at: 7,
        by: "Mina",
        entry: Some(2),
        now: 3.0,
        section: Some(("Chorus", 6.0)),
        tempo,
    }
}

fn say(kind: CallKind) -> CallAction {
    CallAction::Say {
        kind,
        text: None,
        lands_at: None,
    }
}

fn words(text: &str) -> CallAction {
    CallAction::Say {
        kind: CallKind::Custom,
        text: Some(text.into()),
        lands_at: None,
    }
}

#[test]
fn whats_next_lands_as_the_section_ends_and_the_rest_stand_for_eight_bars() {
    let tempo = tempo();
    for (kind, text, lands_at, over_at) in [
        (CallKind::Again, "Chorus again", Some(6.0), 6.0),
        (CallKind::Bridge, "Bridge", Some(6.0), 6.0),
        (CallKind::Out, "Out", Some(6.0), 6.0),
        (CallKind::LastTime, "Last time", Some(6.0), 6.0),
        (CallKind::End, "End", Some(6.0), 6.0),
        // From bar 2 to bar 10, the sixth of the faster ones.
        (CallKind::Vamp, "Vamp", None, 13.0),
        (CallKind::Down, "Down", None, 13.0),
        (CallKind::Build, "Build", None, 13.0),
    ] {
        let call = Calls::default().apply(&say(kind), &here(&tempo)).unwrap().standing.unwrap();
        assert_eq!((call.kind, call.text.as_str(), call.lands_at), (kind, text, lands_at));
        assert!((call.over_at.unwrap() - over_at).abs() < 1e-6, "{kind:?}: {:?}", call.over_at);
        assert_eq!((call.by.as_str(), call.at, call.entry, call.queued), ("Mina", 7, Some(2), false));
    }
    // With no section playing it happens nowhere in particular.
    let nowhere = Here {
        section: None,
        ..here(&tempo)
    };
    let call = Calls::default().apply(&say(CallKind::Again), &nowhere).unwrap().standing.unwrap();
    assert_eq!((call.text.as_str(), call.lands_at), ("Again", None));
}

#[test]
fn a_call_of_ones_own_says_its_words_and_no_more_than_can_be_read() {
    let tempo = tempo();
    let calls = Calls::default();
    let said = calls.apply(&words("  Watch the drums "), &here(&tempo)).unwrap();
    assert_eq!(said.standing.unwrap().text, "Watch the drums");
    let long = "a".repeat(MOST_LETTERS + 1);
    assert_eq!(
        calls.apply(&words(&long), &here(&tempo)),
        Err(CallError::TextTooLong { most: MOST_LETTERS })
    );
    assert_eq!(calls.apply(&words(" "), &here(&tempo)), Err(CallError::NoWords));
    assert_eq!(calls.apply(&say(CallKind::Custom), &here(&tempo)), Err(CallError::NoWords));
    // A section's own long name is cut, never refused.
    let name = "b".repeat(80);
    let there = Here {
        section: Some((&name, 6.0)),
        ..here(&tempo)
    };
    let again = calls.apply(&say(CallKind::Again), &there).unwrap().standing.unwrap();
    assert_eq!(again.text.chars().count(), MOST_LETTERS);
    for gone in [3.0, 1.0, f64::NAN, f64::INFINITY] {
        let there = CallAction::Say {
            kind: CallKind::Out,
            text: None,
            lands_at: Some(gone),
        };
        assert_eq!(calls.apply(&there, &here(&tempo)), Err(CallError::GoneBy), "{gone}");
    }
}

#[test]
fn a_new_call_replaces_the_standing_one_and_clearing_takes_it_off() {
    let tempo = tempo();
    let here = here(&tempo);
    let first = Calls::default().apply(&say(CallKind::Again), &here).unwrap();
    let second = first.apply(&say(CallKind::Out), &here).unwrap();
    assert_eq!(second.standing.as_ref().map(|call| call.kind), Some(CallKind::Out));
    assert_eq!((first.turn, second.turn), (1, 2));
    let cleared = second.apply(&CallAction::Clear, &here).unwrap();
    assert_eq!((cleared.standing.as_ref(), cleared.turn), (None, 3));
    assert_eq!(cleared.apply(&CallAction::Clear, &here), Err(CallError::NothingStanding));
}

#[test]
fn speaking_is_turned_on_and_off_with_the_call_left_standing() {
    let tempo = tempo();
    let here = here(&tempo);
    let calls = Calls::default().apply(&say(CallKind::Out), &here).unwrap();
    let spoken = calls.apply(&CallAction::SetSpoken { on: true }, &here).unwrap();
    assert!(spoken.spoken);
    assert_eq!(spoken.standing, calls.standing);
    assert!(spoken.cleared(1).spoken, "it stays on for the next call");
    assert!(!spoken.apply(&CallAction::SetSpoken { on: false }, &here).unwrap().spoken);
}

#[test]
fn a_call_expires_when_the_playhead_passes_it() {
    let tempo = tempo();
    let call = Calls::default()
        .apply(&say(CallKind::Again), &here(&tempo))
        .unwrap()
        .standing
        .unwrap();
    let entry = Some(2);
    assert!(!call.is_over(entry, 3.0, 5.9));
    assert!(call.is_over(entry, 5.9, 6.0));
    assert!(call.is_over(entry, 5.9, 2.0), "it happened: the song went on from somewhere else");
    assert!(!call.is_over(entry, 4.0, 2.0), "put back by hand");
    assert!(call.is_over(Some(3), 4.0, 4.1), "another song");
    let till_cleared = Call { over_at: None, ..call };
    assert!(!till_cleared.is_over(entry, 5.9, 60.0));
}

#[test]
fn bars_to_go_counts_down_through_a_tempo_change() {
    let tempo = tempo();
    let mut call = Calls::default()
        .apply(&say(CallKind::Out), &here(&tempo))
        .unwrap()
        .standing
        .unwrap();
    // The seventh bar: four of two seconds, two of one.
    call.lands_at = Some(10.0);
    let at = [0.0, 1.99, 2.0, 7.9, 8.0, 8.99, 9.0, 9.99, 10.0, 12.0];
    let bars = at.map(|now| bars_to_go(&call, now, &tempo).unwrap());
    assert_eq!(bars, [6, 6, 5, 3, 2, 2, 1, 1, 0, 0]);
    call.lands_at = None;
    assert_eq!(bars_to_go(&call, 0.0, &tempo), None);
}

#[test]
fn the_latest_wins_whoever_is_heard_first() {
    let tempo = tempo();
    let at = |at| Here { at, ..here(&tempo) };
    let first = Calls::default().apply(&say(CallKind::Again), &at(1)).unwrap();
    // Two said at once, neither having heard the other.
    let (out, bridge) = (
        first.apply(&say(CallKind::Out), &at(1)).unwrap(),
        first.apply(&say(CallKind::Bridge), &at(2)).unwrap(),
    );
    let all = [first, out, bridge.clone()];
    for order in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
        let end = order.iter().fold(Calls::default(), |calls, n| calls.merged(all[*n].clone()));
        assert_eq!(end, bridge, "{order:?}");
    }
}

#[test]
fn every_refusal_says_why() {
    for (error, why) in [
        (CallError::TextTooLong { most: 40 }, "a call is at most 40 characters"),
        (CallError::NoWords, "a call of one's own needs its words"),
        (CallError::GoneBy, "the song is past the place that call is for"),
        (CallError::NothingStanding, "no call is standing"),
    ] {
        assert_eq!(error.to_string(), why);
    }
}
