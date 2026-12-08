//! Filters, targets and the logical editor's transform (#836).

extern crate std;

use std::vec;

use item::{ItemAction, Items};
use spelling::{Letter, Spelling};
use tempo_map::TempoMap;
use track::TrackId;

use super::filter::{BeatPositions, InScale, Span};
use super::tools::{Grid, Scale};
use super::*;

const ID: ItemId = ItemId(1);

fn n(id: u64) -> NoteId {
    NoteId(id)
}

/// A bar of hi-hat sixteenths on 42 (louder on the beat), a kick on 36 at
/// each beat on channel 9, a muted spelt C#4 with an accent.
fn content() -> MidiItem {
    let mut c = MidiItem::new();
    for k in 0..16u64 {
        c.notes
            .insert(n(k + 1), Note::new(k as i64 * 240, 120, 42, if k % 4 == 0 { 110 } else { 70 }));
    }
    for k in 0..4u64 {
        c.notes.insert(
            n(50 + k),
            Note {
                channel: 9,
                ..Note::new(k as i64 * 960, 240, 36, 120)
            },
        );
    }
    c.notes.insert(
        n(99),
        Note {
            muted: true,
            spelling: Some(Spelling::new(Letter::C, 1)),
            ..Note::new(0, 1920, 61, 60)
        },
    );
    c.notation.insert(n(99), vec![Notation::new(NotationKind::Articulation, "accent")]);
    c
}

fn matching(filter: NoteFilter) -> usize {
    content().matching(&filter).len()
}

#[test]
fn matching_reads_each_term() {
    assert_eq!(matching(NoteFilter::default()), 21, "no terms: every note");
    assert_eq!(
        matching(NoteFilter {
            pitches: Some(vec![42]),
            ..Default::default()
        }),
        16
    );
    assert_eq!(
        matching(NoteFilter {
            pitch_classes: Some(vec![0]),
            ..Default::default()
        }),
        4,
        "36 is a C"
    );
    assert_eq!(
        matching(NoteFilter {
            channels: Some(vec![9]),
            ..Default::default()
        }),
        4
    );
    assert_eq!(
        matching(NoteFilter {
            velocity: Some(Span { low: 100, high: 127 }),
            ..Default::default()
        }),
        8
    );
    assert_eq!(
        matching(NoteFilter {
            length: Some(Span { low: 200, high: 300 }),
            ..Default::default()
        }),
        4
    );
    assert_eq!(
        matching(NoteFilter {
            time: Some(Span { low: 960, high: 1919 }),
            ..Default::default()
        }),
        5
    );
    let off_beat_sixteenths = BeatPositions {
        grid: Grid::straight(240),
        cycle: 2,
        steps: vec![1],
    };
    assert_eq!(
        matching(NoteFilter {
            beat_positions: Some(off_beat_sixteenths),
            ..Default::default()
        }),
        8
    );
    let c_major = Scale::major(Spelling::new(Letter::C, 0));
    assert_eq!(
        matching(NoteFilter {
            in_scale: Some(InScale {
                scale: c_major.clone(),
                inside: false
            }),
            ..Default::default()
        }),
        17,
        "42 (F#) and 61 (C#)"
    );
    assert_eq!(
        matching(NoteFilter {
            muted: Some(true),
            ..Default::default()
        }),
        1
    );
    assert_eq!(
        matching(NoteFilter {
            has_notation: Some(true),
            ..Default::default()
        }),
        1
    );
    assert_eq!(
        matching(NoteFilter {
            spelled: Some(true),
            ..Default::default()
        }),
        1
    );
}

#[test]
fn terms_combine_with_and() {
    let off = BeatPositions {
        grid: Grid::straight(240),
        cycle: 2,
        steps: vec![1],
    };
    let filter = NoteFilter {
        pitches: Some(vec![42]),
        beat_positions: Some(off),
        velocity: Some(Span { low: 1, high: 80 }),
        ..Default::default()
    };
    assert_eq!(matching(filter), 8);
}

#[test]
fn matching_events_by_lane_and_value() {
    let mut c = content();
    for (k, value) in [10, 64, 100].into_iter().enumerate() {
        c.events.insert(
            EventId(k as u64),
            Event {
                at: k as i64 * 960,
                body: Body::Channel {
                    channel: 0,
                    message: Message::Controller { controller: 1, value },
                    shape: CurveShape::Square,
                },
            },
        );
    }
    let filter = EventFilter {
        lane: Some(Lane::Controller(1)),
        value: Some(Span { low: 50, high: 127 }),
        ..Default::default()
    };
    assert_eq!(c.matching_events(&filter), vec![EventId(1), EventId(2)]);
}

#[test]
fn a_bare_list_of_ids_still_reads_as_a_target() {
    let old: MidiItemAction = serde_json::from_str(r#"{"action": "set_velocity", "id": 1, "notes": [1, 2], "velocity": 90}"#).unwrap();
    assert_eq!(
        old,
        MidiItemAction::SetVelocity {
            id: ID,
            notes: Target::Notes(vec![n(1), n(2)]),
            velocity: 90
        }
    );
    let by_filter: MidiItemAction =
        serde_json::from_str(r#"{"action": "set_velocity", "id": 1, "notes": {"filter": {"pitches": [36]}}, "velocity": 90}"#).unwrap();
    let after = content().apply(&by_filter).unwrap();
    assert!(after.notes.values().filter(|note| note.pitch == 36).all(|note| note.velocity == 90));
    assert_eq!(
        serde_json::to_string(&Target::Notes(vec![n(3)])).unwrap(),
        "[3]",
        "a list writes as a bare list too"
    );
}

fn items() -> Items {
    Items::from_items([content().item(ID, TrackId(1), 0.0, 2.0)])
}

/// "Every off-beat sixteenth hi-hat softer by 20": the showcase's case.
fn softer_off_beats() -> MidiItemAction {
    let filter = NoteFilter {
        pitches: Some(vec![42]),
        beat_positions: Some(BeatPositions {
            grid: Grid::straight(240),
            cycle: 2,
            steps: vec![1],
        }),
        ..Default::default()
    };
    MidiItemAction::Transform {
        id: ID,
        target: filter.into(),
        steps: vec![MidiItemAction::NudgeVelocity {
            id: ID,
            notes: Target::default(),
            by: -20,
        }],
    }
}

#[test]
fn transform_is_one_undo_step() {
    let actions = softer_off_beats().to_item_actions(&items(), &TempoMap::default()).unwrap();
    assert_eq!(actions.len(), 1, "one item action: one step of history");
    let ItemAction::SetItemData { data, .. } = &actions[0] else {
        panic!("data")
    };
    let after = MidiItem::from_data(data).unwrap();
    let off_beats: std::vec::Vec<u8> = (2..=16).step_by(2).map(|k| after.notes[&n(k)].velocity).collect();
    assert!(off_beats.iter().all(|v| *v == 50), "70 less 20: {off_beats:?}");
    assert_eq!(after.notes[&n(1)].velocity, 110, "on the beat: untouched");
}

#[test]
fn transform_steps_run_in_order_on_what_is_left() {
    let filter = NoteFilter {
        channels: Some(vec![9]),
        ..Default::default()
    };
    let steps = vec![
        MidiItemAction::RemoveDuplicateNotes {
            id: ID,
            notes: Target::default(),
            tolerance: 0,
        },
        MidiItemAction::TransposeNotes {
            id: ID,
            notes: Target::default(),
            semitones: 2,
        },
        MidiItemAction::SetNoteLength {
            id: ID,
            notes: Target::default(),
            length: 120,
        },
    ];
    let after = content()
        .apply(&MidiItemAction::Transform {
            id: ID,
            target: filter.into(),
            steps,
        })
        .unwrap();
    assert!(
        after
            .notes
            .values()
            .filter(|note| note.channel == 9)
            .all(|note| note.pitch == 38 && note.length == 120)
    );
}

#[test]
fn the_first_refusing_step_refuses_the_whole() {
    let steps = vec![
        MidiItemAction::TransposeNotes {
            id: ID,
            notes: Target::default(),
            semitones: 2,
        },
        MidiItemAction::SetNoteLength {
            id: ID,
            notes: Target::default(),
            length: 0,
        },
    ];
    let c = content();
    assert_eq!(
        c.apply(&MidiItemAction::Transform {
            id: ID,
            target: vec![n(1)].into(),
            steps
        }),
        Err(MidiItemError::TooShort)
    );
    assert_eq!(
        c.apply(&MidiItemAction::Transform {
            id: ID,
            target: vec![n(1)].into(),
            steps: vec![]
        }),
        Err(MidiItemError::EmptyTransform)
    );
    let nested = MidiItemAction::Transform {
        id: ID,
        target: vec![n(1)].into(),
        steps: vec![softer_off_beats()],
    };
    assert_eq!(c.apply(&nested), Err(MidiItemError::BadAmount));
}

#[test]
fn a_filter_that_isn_t_one_is_refused() {
    let bad = NoteFilter {
        beat_positions: Some(BeatPositions {
            grid: Grid::straight(0),
            cycle: 2,
            steps: vec![1],
        }),
        ..Default::default()
    };
    assert_eq!(
        content().apply(&MidiItemAction::SetVelocity {
            id: ID,
            notes: bad.into(),
            velocity: 90
        }),
        Err(MidiItemError::BadAmount)
    );
}
