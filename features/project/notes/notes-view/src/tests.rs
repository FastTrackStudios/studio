use marker::{MarkId, PointOfInterest, PointOfInterestAction, PointsOfInterest};

use crate::model::{self, add, cleared, removed, shown, ticked, time, typed};

fn points() -> PointsOfInterest {
    PointsOfInterest::from_parts([
        PointOfInterest {
            id: MarkId(7),
            at: 65.25,
            note: "Bass late into the chorus".into(),
            done: false,
        },
        PointOfInterest {
            id: MarkId(3),
            at: 12.0,
            note: "Click on the count-in".into(),
            done: true,
        },
    ])
}

#[test]
fn the_notes_are_listed_in_time_order_with_how_many_are_open() {
    let shown = shown(&points());
    assert_eq!(
        shown
            .rows
            .iter()
            .map(|row| (row.id, row.time.as_str(), row.done))
            .collect::<Vec<_>>(),
        [(MarkId(3), "0:12.0", true), (MarkId(7), "1:05.3", false)]
    );
    assert_eq!(shown.open, 1);
    assert_eq!(time(0.0), "0:00.0");
    assert_eq!(time(600.04), "10:00.0");
}

#[test]
fn a_new_note_goes_at_the_playhead_with_an_id_past_every_mark() {
    let added = add(30.5, [MarkId(3), MarkId(7), MarkId(40)]);
    assert_eq!(
        added,
        PointOfInterestAction::AddPointOfInterest {
            point: PointOfInterest {
                id: MarkId(41),
                at: 30.5,
                note: String::new(),
                done: false
            }
        }
    );
    let applied = points().apply(&added).expect("the contract takes it");
    assert_eq!(applied.points().len(), 3);
    assert!(
        matches!(add(-2.0, []), PointOfInterestAction::AddPointOfInterest { point } if point.at == 0.0 && point.id == MarkId(1)),
        "never before the start"
    );
}

#[test]
fn each_gesture_is_one_action_the_contract_takes() {
    let shown = shown(&points());
    let open = &shown.rows[1];
    assert_eq!(typed(open, "Bass late into the chorus"), None, "unchanged: nothing");
    let retyped = typed(open, "Bass late into CH 2").expect("changed");
    assert_eq!(
        points().apply(&retyped).unwrap().point(MarkId(7)).map(|point| point.note.as_str()),
        Some("Bass late into CH 2")
    );
    assert_eq!(
        points().apply(&ticked(open)).unwrap().point(MarkId(7)).map(|point| point.done),
        Some(true)
    );
    assert_eq!(points().apply(&removed(open)).unwrap().points().len(), 1);
    let clear = cleared(&shown).expect("one is done");
    assert_eq!(
        points()
            .apply(&clear)
            .unwrap()
            .points()
            .iter()
            .map(|point| point.id)
            .collect::<Vec<_>>(),
        [MarkId(7)]
    );
    assert_eq!(
        cleared(&model::shown(&PointsOfInterest::default())),
        None,
        "nothing done: nothing to clear"
    );
}
