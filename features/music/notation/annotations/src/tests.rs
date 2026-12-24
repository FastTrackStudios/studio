use alloc::string::{String, ToString};
use alloc::vec;

use super::*;

fn ink(id: u64) -> Mark {
    Mark {
        id,
        on: Anchor {
            section: "Verse 2".to_string(),
            bar: 3,
        },
        colour: Colour::Blue,
        kind: Kind::Ink {
            points: vec![Point { across: 0.1, down: -0.5 }, Point { across: 0.6, down: 0.4 }],
        },
    }
}

fn words(id: u64, words: &str) -> Mark {
    Mark {
        kind: Kind::Words {
            at: Point { across: 0.0, down: 1.5 },
            words: words.to_string(),
        },
        ..ink(id)
    }
}

fn draw(mark: Mark) -> AnnotationAction {
    AnnotationAction::Draw { mark }
}

/// The marks after each action in turn.
fn after(actions: &[AnnotationAction]) -> Annotations {
    actions
        .iter()
        .fold(Annotations::default(), |marks, action| marks.apply(action).unwrap().annotations)
}

fn ids(annotations: &Annotations) -> Vec<u64> {
    annotations.marks().iter().map(|mark| mark.id).collect()
}

#[test]
fn a_mark_is_drawn_over_the_ones_before_it_and_rubbed_out_alone() {
    let marks = after(&[draw(ink(1)), draw(words(2, "breathe")), draw(ink(3))]);
    assert_eq!(ids(&marks), [1, 2, 3]);
    assert_eq!(ids(&marks.apply(&AnnotationAction::Erase { id: 2 }).unwrap().annotations), [1, 3]);
}

#[test]
fn every_action_is_taken_back() {
    let marks = after(&[draw(ink(1)), draw(words(2, "breathe"))]);
    let kinds = |marks: &Annotations| marks.marks().iter().map(|mark| mark.kind.clone()).collect::<Vec<_>>();
    for action in [draw(ink(3)), AnnotationAction::Erase { id: 2 }, AnnotationAction::Clear] {
        let done = marks.apply(&action).unwrap();
        assert_ne!(kinds(&done.annotations), kinds(&marks));
        let back = done
            .undo
            .iter()
            .fold(done.annotations, |marks, action| marks.apply(action).unwrap().annotations);
        assert_eq!(kinds(&back), kinds(&marks), "{action:?} taken back");
    }
}

#[test]
fn what_isnt_a_mark_is_refused_and_says_why() {
    let marks = after(&[draw(ink(1))]);
    let refused = |action: AnnotationAction| marks.apply(&action).unwrap_err();
    assert_eq!(
        refused(draw(Mark {
            kind: Kind::Ink { points: vec![] },
            ..ink(2)
        })),
        AnnotationError::Empty
    );
    assert_eq!(refused(draw(words(2, "  "))), AnnotationError::Empty);
    assert_eq!(refused(draw(words(2, &"a".repeat(MOST_LETTERS + 1)))), AnnotationError::TooLong);
    let point = Point { across: 0.0, down: 0.0 };
    assert_eq!(
        refused(draw(Mark {
            kind: Kind::Highlight {
                points: vec![point; MOST_POINTS + 1]
            },
            ..ink(2)
        })),
        AnnotationError::TooLong
    );
    let nowhere = Point {
        across: f32::NAN,
        down: 0.0,
    };
    assert_eq!(
        refused(draw(Mark {
            kind: Kind::Ink { points: vec![nowhere] },
            ..ink(2)
        })),
        AnnotationError::NotAPlace
    );
    assert_eq!(refused(draw(ink(1))), AnnotationError::Taken);
    assert_eq!(refused(AnnotationAction::Erase { id: 9 }), AnnotationError::NoSuchMark);
    assert_eq!(
        Annotations::default().apply(&AnnotationAction::Clear).unwrap_err(),
        AnnotationError::NothingToClear
    );
}

#[test]
fn two_devices_marks_come_together_and_none_rubbed_out_comes_back() {
    let shared = after(&[draw(ink(1)), draw(ink(2))]);
    let phone = shared
        .apply(&AnnotationAction::Erase { id: 1 })
        .unwrap()
        .annotations
        .apply(&draw(ink(3)))
        .unwrap()
        .annotations;
    let tablet = shared.apply(&draw(ink(4))).unwrap().annotations;
    let (one, other) = (phone.merge(&tablet), tablet.merge(&phone));
    assert_eq!(ids(&one), [2, 3, 4]);
    let mut sorted = ids(&other);
    sorted.sort_unstable();
    assert_eq!(sorted, [2, 3, 4], "either way round");
    assert_eq!(one.merge(&tablet), one, "again changes nothing");
    assert_eq!(
        one.apply(&draw(ink(1))).unwrap_err(),
        AnnotationError::Taken,
        "an id is never used twice"
    );
}

#[test]
fn marks_are_kept_as_json_and_read_back() {
    let marks = after(&[draw(ink(1)), draw(words(2, "watch the drummer")), AnnotationAction::Erase { id: 1 }]);
    let json: String = serde_json::to_string(&marks).unwrap();
    assert_eq!(serde_json::from_str::<Annotations>(&json).unwrap(), marks);
    assert_eq!(serde_json::from_str::<Annotations>("{}").unwrap(), Annotations::default());
}

#[test]
fn a_persons_file_is_named_for_them_and_stays_in_its_folder() {
    assert_eq!(file_name("Harbor Lights", "Ann"), "Harbor Lights.Ann.annotations.json");
    assert_eq!(file_name("a", "../ann@band.org"), "a.---ann@band-org.annotations.json");
    assert_eq!(file_name("a", " "), "a.me.annotations.json");
}
