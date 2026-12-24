//! The `notation` contract's promises: every [`NotationDocument`] (the
//! notation document over MIDI items, the fake) does each edit exactly as
//! the rule ([`Score::apply`]) says, refuses what the rule refuses with the
//! same refusal and nothing changed, and keeps every element's id.
//!
//! ```ignore
//! notation_conformance::suite!(|score| Fake::new(score)); // a document holding `score`
//! ```

use notation::{
    Address, Duration, Element, ElementId, NotationAction, NotationDocument, NotationRefusal, Part, PartId, Range, Score, Transposing,
};
use spelling::Interval;

/// The part the promises write in.
const PIANO: PartId = PartId(1);

/// Four bars of 4/4: the chart part and a piano.
fn score() -> Score {
    let mut score = Score::new(4, (4, 4));
    score.parts.push(Part {
        id: PIANO,
        name: "Piano".into(),
        range: (21, 108),
        transposition: 0,
        chart_only: false,
    });
    score
}

fn note(pitch: u8, value: u8) -> Element {
    Element::Note {
        pitch,
        spelling: None,
        duration: Duration::of(value),
    }
}

fn at(bar: u32, tick: u32) -> Address {
    Address::new(PIANO, bar, 1, tick)
}

/// What a piece of each input mode sends: notes entered, a chord symbol
/// and a key on the chart part, a tie, a mark, a move, a transposition, a
/// bar added, a note taken away.
fn edits() -> Vec<NotationAction> {
    let insert = |n: u64, element: Element, at: Address| NotationAction::Insert {
        id: ElementId(n),
        element,
        at,
    };
    vec![
        insert(1, Element::Key { fifths: 1, minor: false }, Address::new(PartId::CHART, 1, 1, 0)),
        insert(
            2,
            Element::Slash { duration: Duration::WHOLE },
            Address::new(PartId::CHART, 1, 1, 0),
        ),
        insert(3, Element::ChordSymbol { symbol: "G".into() }, Address::new(PartId::CHART, 1, 1, 0)),
        insert(10, note(67, 2), at(1, 0)),
        insert(11, note(67, 2), at(1, 1920)),
        insert(12, note(71, 4), at(2, 0)),
        NotationAction::Tie {
            id: ElementId(20),
            from: ElementId(10),
            to: ElementId(11),
        },
        NotationAction::Attach {
            id: ElementId(21),
            mark: Element::Articulation { name: "accent".into() },
            to: ElementId(12),
        },
        NotationAction::Move {
            ids: vec![ElementId(12)],
            ticks: 960,
        },
        NotationAction::Transpose {
            range: Range {
                from: at(1, 0),
                to: at(4, 0),
                parts: Vec::new(),
            },
            interval: Interval::new(1, 2),
            mode: Transposing::Diatonic,
        },
        NotationAction::InsertBars { after: 1, count: 1 },
        NotationAction::Remove { ids: vec![ElementId(11)] },
    ]
}

/// Each edit done as the rule does it, in order: the document's score is
/// the rule's after every one.
pub fn every_edit_is_done_as_the_rule_says<D: NotationDocument>(new: impl Fn(Score) -> D) {
    let mut document = new(score());
    let mut expected = score();
    for action in edits() {
        expected
            .apply(&action)
            .unwrap_or_else(|why| panic!("the rule allows {action:?}: {why}"));
        document
            .execute(action.clone())
            .unwrap_or_else(|why| panic!("the document does {action:?}: {why}"));
        assert_eq!(document.score(), expected, "after {action:?}");
    }
}

/// What the rule refuses the document refuses, the same way, with
/// nothing changed.
pub fn a_refusal_is_the_rule_s_and_changes_nothing<D: NotationDocument>(new: impl Fn(Score) -> D) {
    let mut start = score();
    start
        .apply(&NotationAction::Insert {
            id: ElementId(1),
            element: note(60, 2),
            at: at(1, 0),
        })
        .expect("a half note");
    let refused = [
        (
            NotationAction::Insert {
                id: ElementId(2),
                element: note(62, 1),
                at: at(1, 1920),
            },
            NotationRefusal::DoesNotFit { bar: 1, over_by: 1920 },
        ),
        (
            NotationAction::Insert {
                id: ElementId(2),
                element: note(60, 4),
                at: Address::new(PartId::CHART, 1, 1, 0),
            },
            NotationRefusal::PartIsChartOnly { part: PartId::CHART },
        ),
        (
            NotationAction::Remove { ids: vec![ElementId(9)] },
            NotationRefusal::NoSuchElement { id: ElementId(9) },
        ),
        (
            NotationAction::SetPitch {
                id: ElementId(1),
                pitch: 120,
                spelling: None,
            },
            NotationRefusal::OutOfRange {
                instrument: "Piano".into(),
                pitch: 120,
            },
        ),
    ];
    for (action, why) in refused {
        let mut document = new(start.clone());
        assert_eq!(start.check(&action), Err(why.clone()), "the rule refuses {action:?}");
        assert_eq!(document.execute(action), Err(why));
        assert_eq!(document.score(), start, "nothing changed");
    }
}

/// An element keeps its id through every edit that doesn't take it away
/// (or what it's attached to): a selection made before an edit still
/// names the same things after.
pub fn ids_are_kept<D: NotationDocument>(new: impl Fn(Score) -> D) {
    let mut document = new(score());
    for action in edits() {
        let mut kept = document.score();
        kept.apply(&action).expect("allowed");
        document.execute(action).expect("allowed");
        let after = document.score();
        for placed in &kept.elements {
            assert_eq!(
                after.element(placed.id).map(|p| &p.element),
                Some(&placed.element),
                "element {} is still there",
                placed.id.0
            );
        }
    }
}

/// Each promise is a test in the crate that calls this, `$new` making a
/// document that holds a given score.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        #[test]
        fn every_edit_is_done_as_the_rule_says() {
            $crate::every_edit_is_done_as_the_rule_says($new);
        }

        #[test]
        fn a_refusal_is_the_rule_s_and_changes_nothing() {
            $crate::a_refusal_is_the_rule_s_and_changes_nothing($new);
        }

        #[test]
        fn ids_are_kept() {
            $crate::ids_are_kept($new);
        }
    };
}
