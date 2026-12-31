extern crate std;

use std::{string::ToString, vec, vec::Vec};

use item::{ItemAction, Items};
use proptest::prelude::*;
use tempo_map::{TempoMap, TimeSignature};
use track::TrackId;

use super::*;

fn n(id: u64) -> NoteId {
    NoteId(id)
}

fn e(id: u64) -> EventId {
    EventId(id)
}

/// A bar of four quarter-note C, E, G, C on channel 0, and a CC 1 at 0.
fn content() -> MidiItem {
    let mut content = MidiItem::new();
    for (i, pitch) in [60u8, 64, 67, 72].into_iter().enumerate() {
        content.notes.insert(n(i as u64 + 1), Note::new(i as i64 * 960, 960, pitch, 100));
    }
    content.events.insert(
        e(1),
        Event {
            at: 0,
            body: Body::Channel {
                channel: 0,
                message: Message::Controller { controller: 1, value: 64 },
                shape: CurveShape::Square,
            },
        },
    );
    content
}

const ID: ItemId = ItemId(1);

fn items() -> Items {
    Items::from_items([
        content().item(ID, TrackId(1), 0.0, 2.0),
        Item::new(ItemId(2), TrackId(1), "audio", 0.0, 1.0),
    ])
}

fn after(action: MidiItemAction) -> MidiItem {
    let actions = action.to_item_actions(&items(), &TempoMap::default()).unwrap();
    let ItemAction::SetItemData { data, .. } = &actions[0] else {
        panic!("data")
    };
    MidiItem::from_data(data).unwrap()
}

fn refused(action: MidiItemAction) -> MidiItemError {
    action.to_item_actions(&items(), &TempoMap::default()).unwrap_err()
}

fn all() -> Vec<NoteId> {
    vec![n(1), n(2), n(3), n(4)]
}

fn cc(at: i64, controller: u8, value: u8) -> Event {
    Event {
        at,
        body: Body::Channel {
            channel: 0,
            message: Message::Controller { controller, value },
            shape: CurveShape::Linear,
        },
    }
}

#[test]
fn content_reads_back_from_its_fields_and_leaves_other_fields_alone() {
    let mut data = content().write_into(&KindData::new());
    data.insert("chart:chord".to_string(), KindValue::Text("Cmaj".to_string()));
    let read = MidiItem::from_data(&data).unwrap();
    assert_eq!(read, content());
    let again = read.write_into(&data);
    assert_eq!(
        again["chart:chord"],
        KindValue::Text("Cmaj".to_string()),
        "a field that isn't MIDI's is kept"
    );
    let mut bad = data.clone();
    bad.insert("note:9".to_string(), KindValue::Text("0 0 60 100 0 0 64".to_string()));
    assert_eq!(MidiItem::from_data(&bad), None, "a note of no length");
    bad.insert("note:9".to_string(), KindValue::Text("nonsense".to_string()));
    assert_eq!(MidiItem::from_data(&bad), None);
    assert_eq!(MidiItem::from_data(&KindData::new()), Some(MidiItem::new()), "an empty MIDI item");
}

#[test]
fn every_kind_of_event_reads_back_from_its_line() {
    for body in [
        Body::Channel {
            channel: 3,
            message: Message::PitchBend { value: -8192 },
            shape: CurveShape::Bezier,
        },
        Body::Channel {
            channel: 15,
            message: Message::Program { program: 5 },
            shape: CurveShape::Square,
        },
        Body::Channel {
            channel: 0,
            message: Message::ChannelPressure { pressure: 9 },
            shape: CurveShape::FastEnd,
        },
        Body::Channel {
            channel: 0,
            message: Message::PolyPressure { note: 60, pressure: 9 },
            shape: CurveShape::SlowStartEnd,
        },
        Body::Expression {
            note: n(1),
            dimension: Dimension::Tuning,
            value: -0.25,
        },
        Body::Sysex {
            bytes: vec![0xf0, 0x7e, 0x01, 0xf7],
        },
        Body::Text {
            kind: TextKind::Lyric,
            text: "a word with spaces".to_string(),
        },
        Body::Text {
            kind: TextKind::Marker,
            text: String::new(),
        },
        Body::Key { sharps: -3, minor: true },
    ] {
        let event = Event { at: 480, body };
        assert_eq!(Event::decode(&event.encode()), Some(event.clone()), "{}", event.encode());
    }
    assert_eq!(Event::decode("0 cc 0 0 1"), None, "a field short");
    assert_eq!(Event::decode("0 nonsense 1"), None);
}

#[test]
fn adding_and_removing_notes() {
    let added = after(MidiItemAction::AddNotes {
        id: ID,
        notes: vec![NewNote {
            id: n(9),
            note: Note::new(0, 240, 48, 90),
        }],
    });
    assert_eq!(added.notes[&n(9)].pitch, 48);
    let removed = after(MidiItemAction::RemoveNotes {
        id: ID,
        notes: vec![n(1)].into(),
    });
    assert!(!removed.notes.contains_key(&n(1)));
    assert_eq!(
        refused(MidiItemAction::AddNotes {
            id: ID,
            notes: vec![NewNote {
                id: n(1),
                note: Note::new(0, 1, 60, 1)
            }]
        }),
        MidiItemError::NoteExists { note: n(1) }
    );
    assert_eq!(
        refused(MidiItemAction::RemoveNotes {
            id: ID,
            notes: vec![n(9)].into()
        }),
        MidiItemError::NoSuchNote { note: n(9) }
    );
}

#[test]
fn a_note_out_of_range_is_refused_whole() {
    let add = |note| {
        refused(MidiItemAction::AddNotes {
            id: ID,
            notes: vec![NewNote { id: n(9), note }],
        })
    };
    assert_eq!(add(Note::new(-1, 10, 60, 100)), MidiItemError::BeforeTheContent);
    assert_eq!(add(Note::new(0, 0, 60, 100)), MidiItemError::TooShort);
    assert_eq!(add(Note::new(0, 10, 128, 100)), MidiItemError::PitchOutOfRange);
    assert_eq!(add(Note::new(0, 10, 60, 0)), MidiItemError::VelocityOutOfRange);
    assert_eq!(
        add(Note {
            channel: 16,
            ..Note::new(0, 10, 60, 1)
        }),
        MidiItemError::ChannelOutOfRange
    );
    assert_eq!(
        add(Note {
            release: 200,
            ..Note::new(0, 10, 60, 1)
        }),
        MidiItemError::VelocityOutOfRange
    );
}

#[test]
fn refused_for_an_item_that_isnt_there_or_isnt_midi() {
    assert_eq!(
        refused(MidiItemAction::SetContentLength { id: ItemId(9), length: 0 }),
        MidiItemError::NoSuchItem { id: ItemId(9) }
    );
    assert_eq!(
        refused(MidiItemAction::SetContentLength { id: ItemId(2), length: 0 }),
        MidiItemError::NotMidi { id: ItemId(2) }
    );
}

#[test]
fn moving_resizing_transposing_and_setting_a_note() {
    let moved = after(MidiItemAction::MoveNotes {
        id: ID,
        notes: vec![n(2)].into(),
        ticks: 240,
        semitones: -1,
    });
    assert_eq!((moved.notes[&n(2)].start, moved.notes[&n(2)].pitch), (1200, 63));
    assert_eq!(
        refused(MidiItemAction::MoveNotes {
            id: ID,
            notes: vec![n(1)].into(),
            ticks: -1,
            semitones: 0
        }),
        MidiItemError::BeforeTheContent
    );
    let resized = after(MidiItemAction::ResizeNote {
        id: ID,
        note: n(1),
        start: 10,
        length: 20,
    });
    assert_eq!((resized.notes[&n(1)].start, resized.notes[&n(1)].length), (10, 20));
    assert_eq!(
        refused(MidiItemAction::ResizeNote {
            id: ID,
            note: n(1),
            start: 0,
            length: 0
        }),
        MidiItemError::TooShort
    );
    let up = after(MidiItemAction::TransposeNotes {
        id: ID,
        notes: all().into(),
        semitones: 12,
    });
    assert_eq!(up.notes[&n(4)].pitch, 84);
    assert_eq!(
        refused(MidiItemAction::TransposeNotes {
            id: ID,
            notes: all().into(),
            semitones: 60
        }),
        MidiItemError::PitchOutOfRange
    );
    let set = after(MidiItemAction::SetNote {
        id: ID,
        note: n(1),
        value: Note {
            muted: true,
            ..Note::new(5, 5, 1, 1)
        },
    });
    assert!(set.notes[&n(1)].muted);
    assert_eq!(
        refused(MidiItemAction::SetNote {
            id: ID,
            note: n(9),
            value: Note::new(5, 5, 1, 1)
        }),
        MidiItemError::NoSuchNote { note: n(9) }
    );
}

#[test]
fn velocity_edits() {
    assert_eq!(
        after(MidiItemAction::SetVelocity {
            id: ID,
            notes: vec![n(1)].into(),
            velocity: 7
        })
        .notes[&n(1)]
            .velocity,
        7
    );
    assert_eq!(
        refused(MidiItemAction::SetVelocity {
            id: ID,
            notes: vec![n(1)].into(),
            velocity: 0
        }),
        MidiItemError::VelocityOutOfRange
    );
    assert_eq!(
        after(MidiItemAction::NudgeVelocity {
            id: ID,
            notes: vec![n(1)].into(),
            by: 100
        })
        .notes[&n(1)]
            .velocity,
        127,
        "a nudge clamps"
    );
    let nudged = |by, least| MidiItemAction::NudgeNoteLength {
        id: ID,
        notes: vec![n(1)].into(),
        by,
        least,
    };
    let length = after(nudged(0, 1)).notes[&n(1)].length;
    assert_eq!(after(nudged(240, 1)).notes[&n(1)].length, length + 240);
    assert_eq!(after(nudged(-length, 1)).notes[&n(1)].length, 1, "never nothing");
    assert_eq!(after(nudged(-1, 2 * length)).notes[&n(1)].length, length, "a shorter one stays");
    assert_eq!(refused(nudged(1, 0)), MidiItemError::BadAmount);
    let ramp = after(MidiItemAction::RampVelocity {
        id: ID,
        notes: all().into(),
        from: 10,
        to: 100,
    });
    assert_eq!(
        all().iter().map(|id| ramp.notes[id].velocity).collect::<Vec<_>>(),
        [10, 40, 70, 100]
    );
    assert_eq!(
        refused(MidiItemAction::RampVelocity {
            id: ID,
            notes: all().into(),
            from: 0,
            to: 100
        }),
        MidiItemError::VelocityOutOfRange
    );
    let squashed = after(MidiItemAction::ScaleVelocity {
        id: ID,
        notes: vec![n(1)].into(),
        pivot: 64,
        factor: 0.5,
    });
    assert_eq!(squashed.notes[&n(1)].velocity, 82);
    assert_eq!(
        refused(MidiItemAction::ScaleVelocity {
            id: ID,
            notes: vec![n(1)].into(),
            pivot: 64,
            factor: -1.0
        }),
        MidiItemError::BadAmount
    );
}

#[test]
fn mute_and_channels() {
    assert!(
        after(MidiItemAction::SetNotesMuted {
            id: ID,
            notes: vec![n(1)].into(),
            muted: true
        })
        .notes[&n(1)]
            .muted
    );
    assert_eq!(
        after(MidiItemAction::SetNotesChannel {
            id: ID,
            notes: vec![n(1)].into(),
            channel: 9
        })
        .notes[&n(1)]
            .channel,
        9
    );
    assert_eq!(
        refused(MidiItemAction::SetNotesChannel {
            id: ID,
            notes: vec![n(1)].into(),
            channel: 16
        }),
        MidiItemError::ChannelOutOfRange
    );
    let remapped = after(MidiItemAction::RemapChannel { id: ID, from: 0, to: 2 });
    assert!(remapped.notes.values().all(|note| note.channel == 2));
    assert!(matches!(remapped.events[&e(1)].body, Body::Channel { channel: 2, .. }));
    assert_eq!(
        refused(MidiItemAction::RemapChannel { id: ID, from: 0, to: 16 }),
        MidiItemError::ChannelOutOfRange
    );
}

#[test]
fn quantize_pulls_towards_the_grid_by_its_strength() {
    let off = after(MidiItemAction::MoveNotes {
        id: ID,
        notes: vec![n(2)].into(),
        ticks: 100,
        semitones: 0,
    });
    assert_eq!(off.notes[&n(2)].start, 1060);
    let mut items = items();
    items = items
        .apply(&ItemAction::SetItemData {
            id: ID,
            data: off.write_into(&KindData::new()),
        })
        .unwrap();
    let quantize = |strength, ends| {
        let action = MidiItemAction::Quantize {
            id: ID,
            notes: vec![n(2)].into(),
            grid: 480,
            offset: 0,
            strength,
            ends,
        };
        let ItemAction::SetItemData { data, .. } = &action.to_item_actions(&items, &TempoMap::default()).unwrap()[0] else {
            panic!()
        };
        MidiItem::from_data(data).unwrap().notes[&n(2)]
    };
    assert_eq!(quantize(1.0, false).start, 960);
    assert_eq!(quantize(1.0, false).end(), 2020, "the end stays");
    assert_eq!(quantize(0.5, false).start, 1010);
    assert_eq!(quantize(1.0, true).end(), 1920);
    for bad in [
        MidiItemAction::Quantize {
            id: ID,
            notes: all().into(),
            grid: 0,
            offset: 0,
            strength: 1.0,
            ends: false,
        },
        MidiItemAction::Quantize {
            id: ID,
            notes: all().into(),
            grid: 240,
            offset: 0,
            strength: 1.5,
            ends: false,
        },
    ] {
        assert_eq!(refused(bad), MidiItemError::BadAmount);
    }
}

#[test]
fn humanize_is_the_same_for_one_seed_and_stays_in_range() {
    let human = |seed| {
        after(MidiItemAction::Humanize {
            id: ID,
            notes: all().into(),
            timing: 30,
            velocity: 10,
            seed,
        })
    };
    assert_eq!(human(7), human(7));
    assert_ne!(human(7), human(8));
    for note in human(7).notes.values() {
        assert!((note.start % 960 <= 30 || note.start % 960 >= 930) && (90..=110).contains(&note.velocity));
    }
}

#[test]
fn legato_reaches_the_next_note_on_its_pitch() {
    let mut items = items();
    let content = after(MidiItemAction::AddNotes {
        id: ID,
        notes: vec![NewNote {
            id: n(5),
            note: Note::new(3000, 10, 60, 90),
        }],
    });
    items = items
        .apply(&ItemAction::SetItemData {
            id: ID,
            data: content.write_into(&KindData::new()),
        })
        .unwrap();
    let action = MidiItemAction::Legato {
        id: ID,
        notes: vec![n(1), n(2)].into(),
        gap: 10,
    };
    let ItemAction::SetItemData { data, .. } = &action.to_item_actions(&items, &TempoMap::default()).unwrap()[0] else {
        panic!()
    };
    let legato = MidiItem::from_data(data).unwrap();
    assert_eq!(legato.notes[&n(1)].length, 2990, "to the next C, less the gap");
    assert_eq!(legato.notes[&n(2)].length, 960, "no next E: unchanged");
    assert_eq!(
        refused(MidiItemAction::Legato {
            id: ID,
            notes: all().into(),
            gap: -1
        }),
        MidiItemError::BadAmount
    );
}

#[test]
fn split_and_join_notes() {
    let split = after(MidiItemAction::SplitNote {
        id: ID,
        note: n(1),
        at: 240,
        new_id: n(9),
    });
    assert_eq!(
        (split.notes[&n(1)].length, split.notes[&n(9)].start, split.notes[&n(9)].length),
        (240, 240, 720)
    );
    assert_eq!(
        refused(MidiItemAction::SplitNote {
            id: ID,
            note: n(1),
            at: 960,
            new_id: n(9)
        }),
        MidiItemError::NotInsideNote { note: n(1), at: 960 }
    );
    assert_eq!(
        refused(MidiItemAction::SplitNote {
            id: ID,
            note: n(1),
            at: 10,
            new_id: n(2)
        }),
        MidiItemError::NoteExists { note: n(2) }
    );
    let mut items = items();
    items = items
        .apply(&ItemAction::SetItemData {
            id: ID,
            data: split.write_into(&KindData::new()),
        })
        .unwrap();
    let join = MidiItemAction::JoinNotes {
        id: ID,
        first: n(1),
        second: n(9),
    };
    let ItemAction::SetItemData { data, .. } = &join.to_item_actions(&items, &TempoMap::default()).unwrap()[0] else {
        panic!()
    };
    assert_eq!(MidiItem::from_data(data).unwrap(), content(), "split then joined is as it was");
    assert_eq!(
        refused(MidiItemAction::JoinNotes {
            id: ID,
            first: n(1),
            second: n(2)
        }),
        MidiItemError::CantJoinNotes { first: n(1), second: n(2) }
    );
}

#[test]
fn events_are_added_set_moved_and_removed() {
    let added = after(MidiItemAction::AddEvents {
        id: ID,
        events: vec![NewEvent {
            id: e(2),
            event: cc(100, 7, 90),
        }],
    });
    assert_eq!(added.events[&e(2)], cc(100, 7, 90));
    assert_eq!(
        refused(MidiItemAction::AddEvents {
            id: ID,
            events: vec![NewEvent {
                id: e(1),
                event: cc(0, 7, 0)
            }]
        }),
        MidiItemError::EventExists { event: e(1) }
    );
    assert_eq!(
        after(MidiItemAction::SetEvent {
            id: ID,
            event: e(1),
            value: cc(5, 1, 1)
        })
        .events[&e(1)],
        cc(5, 1, 1)
    );
    assert_eq!(
        after(MidiItemAction::MoveEvents {
            id: ID,
            events: vec![e(1)],
            ticks: 10,
            by: 0.0
        })
        .events[&e(1)]
            .at,
        10
    );
    assert_eq!(
        refused(MidiItemAction::MoveEvents {
            id: ID,
            events: vec![e(1)],
            ticks: -10,
            by: 0.0
        }),
        MidiItemError::BeforeTheContent
    );
    assert!(
        after(MidiItemAction::RemoveEvents {
            id: ID,
            events: vec![e(1)]
        })
        .events
        .is_empty()
    );
    assert_eq!(
        refused(MidiItemAction::RemoveEvents {
            id: ID,
            events: vec![e(9)]
        }),
        MidiItemError::NoSuchEvent { event: e(9) }
    );
    let bad = |body| {
        refused(MidiItemAction::AddEvents {
            id: ID,
            events: vec![NewEvent {
                id: e(5),
                event: Event { at: 0, body },
            }],
        })
    };
    assert_eq!(bad(Body::Sysex { bytes: vec![0x01, 0xf7] }), MidiItemError::BadSysex);
    assert_eq!(bad(Body::Key { sharps: 8, minor: false }), MidiItemError::BadKey);
    assert_eq!(
        bad(Body::Expression {
            note: n(9),
            dimension: Dimension::Pan,
            value: 0.5
        }),
        MidiItemError::BadExpression,
        "no such note"
    );
    assert_eq!(
        bad(Body::Expression {
            note: n(1),
            dimension: Dimension::Pan,
            value: 2.0
        }),
        MidiItemError::BadExpression
    );
    assert_eq!(
        bad(Body::Channel {
            channel: 0,
            message: Message::PitchBend { value: 9000 },
            shape: CurveShape::Square
        }),
        MidiItemError::ValueOutOfRange { value: 9000 }
    );
}

#[test]
fn removing_a_note_takes_its_expression_and_joining_moves_it() {
    let with = MidiItemAction::AddEvents {
        id: ID,
        events: vec![NewEvent {
            id: e(5),
            event: Event {
                at: 0,
                body: Body::Expression {
                    note: n(1),
                    dimension: Dimension::Pan,
                    value: 0.5,
                },
            },
        }],
    };
    let content = after(with);
    let gone = content
        .apply(&MidiItemAction::RemoveNotes {
            id: ID,
            notes: vec![n(1)].into(),
        })
        .unwrap();
    assert!(!gone.events.contains_key(&e(5)));
}

#[test]
fn lanes_are_drawn_ramped_scaled_and_erased() {
    let lane = Lane::Controller(1);
    let drawn = after(MidiItemAction::DrawLane {
        id: ID,
        channel: 0,
        lane,
        start: 0,
        end: 960,
        points: vec![
            LanePoint {
                id: e(10),
                at: 0,
                value: 10,
            },
            LanePoint {
                id: e(11),
                at: 480,
                value: 20,
            },
        ],
        shape: CurveShape::Linear,
    });
    assert!(!drawn.events.contains_key(&e(1)), "the old point in the range is replaced");
    assert_eq!(drawn.events.len(), 2);
    let ramp = after(MidiItemAction::RampLane {
        id: ID,
        channel: 0,
        lane,
        start: 0,
        end: 960,
        from: 0,
        to: 120,
        step: 240,
        first: e(20),
    });
    assert_eq!(
        ramp.events
            .values()
            .map(|event| (
                event.at,
                match event.body {
                    Body::Channel { message, .. } => message.value(),
                    _ => -1,
                }
            ))
            .collect::<Vec<_>>(),
        [(0, 0), (240, 30), (480, 60), (720, 90), (960, 120)]
    );
    let scaled = after(MidiItemAction::ScaleLane {
        id: ID,
        channel: 0,
        lane,
        start: 0,
        end: 0,
        pivot: 0,
        factor: 3.0,
    });
    assert!(
        matches!(
            scaled.events[&e(1)].body,
            Body::Channel {
                message: Message::Controller { value: 127, .. },
                ..
            }
        ),
        "kept in range"
    );
    assert!(
        after(MidiItemAction::EraseLane {
            id: ID,
            channel: 0,
            lane,
            start: 0,
            end: 10
        })
        .events
        .is_empty()
    );
    assert!(
        after(MidiItemAction::EraseLane {
            id: ID,
            channel: 1,
            lane,
            start: 0,
            end: 10
        })
        .events
        .len()
            == 1,
        "another channel's lane"
    );
    assert_eq!(
        refused(MidiItemAction::RampLane {
            id: ID,
            channel: 0,
            lane,
            start: 0,
            end: 960,
            from: 0,
            to: 200,
            step: 480,
            first: e(20)
        }),
        MidiItemError::ValueOutOfRange { value: 200 }
    );
    assert_eq!(
        refused(MidiItemAction::RampLane {
            id: ID,
            channel: 0,
            lane,
            start: 0,
            end: 960,
            from: 0,
            to: 1,
            step: 0,
            first: e(20)
        }),
        MidiItemError::BadAmount
    );
    assert_eq!(
        refused(MidiItemAction::RampLane {
            id: ID,
            channel: 0,
            lane,
            start: 0,
            end: i64::MAX,
            from: 0,
            to: 1,
            step: 1,
            first: e(20)
        }),
        MidiItemError::BadAmount,
        "more points than anyone draws"
    );
    assert_eq!(
        refused(MidiItemAction::DrawLane {
            id: ID,
            channel: 0,
            lane,
            start: 0,
            end: 10,
            points: vec![LanePoint {
                id: e(10),
                at: 20,
                value: 1
            }],
            shape: CurveShape::Square
        }),
        MidiItemError::BadAmount
    );
}

#[test]
fn the_content_length() {
    assert_eq!(after(MidiItemAction::SetContentLength { id: ID, length: 7680 }).end(), 7680);
    assert_eq!(content().end(), 3840, "with no length, its last note's end");
    assert_eq!(
        refused(MidiItemAction::SetContentLength { id: ID, length: -1 }),
        MidiItemError::BeforeTheContent
    );
}

#[test]
fn joining_two_items_puts_the_seconds_notes_where_they_play() {
    // The second item starts 2 s (4 quarters at 120) in, 1 quarter into its content.
    let mut second = MidiItem::new();
    second.notes.insert(n(1), Note::new(960, 480, 50, 80));
    let second = Item {
        offset: 0.5,
        ..second.item(ItemId(3), TrackId(1), 2.0, 1.0)
    };
    let mut first = content().item(ID, TrackId(1), 0.0, 2.0);
    first.data.insert(POOL.into(), KindValue::Text("shared".into()));
    let items = Items::from_items([first, second]);
    let actions = MidiItemAction::JoinItems {
        first: ID,
        second: ItemId(3),
    }
    .to_item_actions(&items, &TempoMap::default())
    .unwrap();
    let ItemAction::SetItemData { data, .. } = &actions[0] else {
        panic!()
    };
    assert!(!data.contains_key(POOL));
    let joined = MidiItem::from_data(data).unwrap();
    // Its note plays at 2 s, which is quarter 4 of the first: tick 3840. Its id 1 was taken.
    assert_eq!(joined.notes[&n(5)], Note::new(3840, 480, 50, 80));
    assert_eq!(actions[1], ItemAction::RemoveItem { id: ItemId(3) });
    assert_eq!(
        actions[2],
        ItemAction::TrimItem {
            id: ID,
            start: 0.0,
            end: 3.0
        }
    );
    let refused = |first, second| {
        MidiItemAction::JoinItems { first, second }
            .to_item_actions(&items, &TempoMap::default())
            .unwrap_err()
    };
    assert_eq!(
        refused(ItemId(3), ID),
        MidiItemError::CantJoinItems {
            first: ItemId(3),
            second: ID
        },
        "the second before the first"
    );
    assert_eq!(refused(ID, ID), MidiItemError::CantJoinItems { first: ID, second: ID });
}

#[test]
fn a_midi_items_own_tempo_is_its_ruler() {
    let item = Item {
        ruler: timebase::Ruler::from_igntempo(true, 90.0, 3, 4),
        ..content().item(ID, TrackId(1), 0.0, 4.0)
    };
    let song = TempoMap::constant(140.0, TimeSignature::COMMON);
    let at = item
        .placed(timebase::Timebase::Time)
        .time_of_content_beats(&song, time::Beats(3.0))
        .unwrap();
    assert!(
        (at.0 - 2.0).abs() < 1e-9,
        "note 4 (quarter 3) plays at 2 s at 90 bpm, whatever the song's tempo"
    );
}

#[test]
fn actions_read_as_json_and_the_schema_lists_them() {
    let action: MidiItemAction = serde_json::from_str(
        r#"{"action": "add_notes", "id": 1, "notes": [{"id": 7, "start": 0, "length": 960, "pitch": 60, "velocity": 100}]}"#,
    )
    .unwrap();
    assert_eq!(
        action,
        MidiItemAction::AddNotes {
            id: ID,
            notes: vec![NewNote {
                id: n(7),
                note: Note::new(0, 960, 60, 100)
            }]
        }
    );
    let event: Event = serde_json::from_str(r#"{"at": 0, "type": "text", "kind": "lyric", "text": "la"}"#).unwrap();
    assert_eq!(
        event.body,
        Body::Text {
            kind: TextKind::Lyric,
            text: "la".to_string()
        }
    );
    assert_eq!(
        serde_json::to_value(action_schema()).unwrap()["oneOf"].as_array().unwrap().len(),
        71,
        "the 36 edits, the 23 tools (#835), transform (#836), a note's drawn expression (#841), notes placed on rows (#843), an edit over several items and notes sent to another (#842), lengths nudged (#848), played put back or let go of (#849), and voice, staff, written length and marks (#851)"
    );
}

fn note() -> impl Strategy<Value = Note> {
    (
        0..100_000i64,
        1..10_000i64,
        0..128u8,
        1..128u8,
        0..16u8,
        any::<bool>(),
        0..128u8,
        proptest::option::of(0..7i32),
    )
        .prop_map(|(start, length, pitch, velocity, channel, muted, release, letter)| {
            // Any spelling that names the pitch: on a letter, if it takes two accidentals or fewer.
            let spelling = letter
                .map(|l| Spelling::on_letter(spelling::Letter::at(l), pitch))
                .filter(|s| s.is_valid());
            Note {
                start,
                length,
                pitch,
                velocity,
                channel,
                muted,
                release,
                spelling,
            }
        })
}

proptest! {
    #[test]
    fn any_note_reads_back_from_its_line(note in note()) {
        prop_assert_eq!(Note::decode(&note.encode()), Some(note));
    }

    /// Transposing up then down is where it started, or refused whole.
    #[test]
    fn transposing_there_and_back(semitones in -127..127i32) {
        let up = content().apply(&MidiItemAction::TransposeNotes { id: ID, notes: all().into(), semitones });
        if let Ok(up) = up {
            prop_assert_eq!(up.apply(&MidiItemAction::TransposeNotes { id: ID, notes: all().into(), semitones: -semitones }).unwrap(), content());
        }
    }

    /// Whatever a quantize does, every note is still a note, and full strength lands on the grid.
    #[test]
    fn quantize_keeps_notes_valid(grid in 1..2000i64, offset in 0..100i64, strength in 0.0..=1.0f64, ends in any::<bool>()) {
        let action = MidiItemAction::Quantize { id: ID, notes: all().into(), grid, offset, strength, ends };
        if let Ok(quantized) = content().apply(&action) {
            prop_assert!(quantized.check().is_ok());
            if strength == 1.0 {
                prop_assert!(quantized.notes.values().all(|note| (note.start - offset).rem_euclid(grid) == 0));
            }
        }
    }
}

#[test]
fn a_one_note_change_rereads_one_note() {
    let mut big = MidiItem::new();
    for k in 0..100_000u64 {
        big.notes.insert(n(k), Note::new(k as i64 * 240, 240, 36 + (k % 60) as u8, 100));
    }
    let was = big.write_into(&item::KindData::new());
    // Someone else moves one note: one field changes.
    let moved = big
        .apply(&MidiItemAction::MoveNotes {
            id: ID,
            notes: vec![n(500)].into(),
            ticks: 10,
            semitones: 0,
        })
        .unwrap();
    let now = moved.write_into(&was);
    let (reread, read) = big.reread(&was, &now).unwrap();
    assert_eq!(read, 1, "one field read again, not 100,000");
    assert_eq!(reread, moved);
    assert_eq!(big.reread(&was, &was.clone()).unwrap().1, 0, "shared fields: nothing read");
}

#[test]
fn a_reread_forgets_what_went() {
    let c = content();
    let was = c.write_into(&item::KindData::new());
    let less = c
        .apply(&MidiItemAction::RemoveNotes {
            id: ID,
            notes: vec![n(2)].into(),
        })
        .unwrap();
    let (reread, read) = c.reread(&was, &less.write_into(&was)).unwrap();
    assert_eq!((reread, read), (less, 1));
}

#[test]
fn editing_a_pool_changes_only_the_shared_content() {
    let mut first = content().item(ID, TrackId(1), 0.0, 2.0);
    first.data.insert(POOL.into(), KindValue::Text("pool".into()));
    let mut second = first.clone();
    second.id = ItemId(2);
    second.position = 10.0;
    second.data.insert("own".into(), KindValue::Number(2.0));
    let other = content().item(ItemId(3), TrackId(1), 20.0, 2.0);
    let items = Items::from_items([first, second, other]);
    let edit = MidiItemAction::RemoveNotes {
        id: ID,
        notes: vec![n(1)].into(),
    };
    let edits = edit.to_item_actions(&items, &TempoMap::default()).unwrap();
    assert_eq!(edits.len(), 2);
    let changed = edits.iter().fold(items, |items, edit| items.apply(edit).unwrap());
    let copy = changed.get(ItemId(2)).unwrap();
    assert_eq!(copy.position, 10.0);
    assert_eq!(copy.data["own"], KindValue::Number(2.0));
    assert_eq!(MidiItem::of(copy), MidiItem::of(changed.get(ID).unwrap()));
    assert!(!MidiItem::of(copy).unwrap().notes.contains_key(&n(1)));
    assert!(MidiItem::of(changed.get(ItemId(3)).unwrap()).unwrap().notes.contains_key(&n(1)));
}

#[test]
fn a_moved_point_takes_its_value_along_and_stops_at_its_lanes_edge() {
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, 960, 60, 100));
    content.events.insert(e(1), cc(0, 1, 100));
    content.events.insert(
        e(2),
        Event {
            at: 5,
            body: Body::Expression {
                note: NoteId(1),
                dimension: Dimension::Tuning,
                value: 1.0,
            },
        },
    );
    let by = |by, events: &[EventId]| {
        content.apply(&MidiItemAction::MoveEvents {
            id: ID,
            events: events.to_vec(),
            ticks: 10,
            by,
        })
    };
    let moved = by(2.0, &[e(1), e(2)]).expect("both hold it");
    assert_eq!(moved.events[&e(1)], cc(10, 1, 102));
    assert!(matches!(moved.events[&e(2)].body, Body::Expression { value, .. } if value == 3.0));
    assert_eq!(by(28.0, &[e(1)]), Err(MidiItemError::ValueOutOfRange { value: 128 }));
    assert_eq!(by(200.0, &[e(2)]), Err(MidiItemError::BadExpression));
    assert_eq!(by(f64::NAN, &[e(1)]), Err(MidiItemError::BadAmount));
}

#[test]
fn a_notes_expression_is_drawn_over_what_was_there_and_no_other_dimension() {
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, 960, 60, 100));
    let draw = |content: &MidiItem, dimension, points: &[(u64, i64, f64)]| {
        content.apply(&MidiItemAction::DrawExpression {
            id: ID,
            note: NoteId(1),
            dimension,
            start: 0,
            end: 480,
            points: points
                .iter()
                .map(|(id, at, value)| crate::ExpressionPoint {
                    id: e(*id),
                    at: *at,
                    value: *value,
                })
                .collect(),
        })
    };
    let pressed = draw(&content, Dimension::Pressure, &[(1, 0, 0.5)]).expect("drawn");
    let bent = draw(&pressed, Dimension::Tuning, &[(2, 0, 0.0), (3, 240, 2.0)]).expect("drawn");
    let again = draw(&bent, Dimension::Tuning, &[(4, 120, 1.0)]).expect("drawn over");
    assert_eq!(
        again.events.keys().copied().collect::<Vec<_>>(),
        vec![e(1), e(4)],
        "the pressure kept"
    );
    assert_eq!(draw(&content, Dimension::Tuning, &[(1, 481, 0.0)]), Err(MidiItemError::BadAmount));
    assert_eq!(
        draw(&content, Dimension::Pressure, &[(1, 0, 1.5)]),
        Err(MidiItemError::BadExpression)
    );
    assert_eq!(
        draw(&MidiItem::new(), Dimension::Pressure, &[]),
        Err(MidiItemError::NoSuchNote { note: NoteId(1) })
    );
}

#[test]
fn a_curve_passes_through_every_value_between_its_events_and_a_held_one_none() {
    let mut content = MidiItem::new();
    let point = |at, value, shape| Event {
        at,
        body: Body::Channel {
            channel: 0,
            message: Message::Controller { controller: 1, value },
            shape,
        },
    };
    content.events.insert(e(1), point(0, 0, CurveShape::Linear));
    content.events.insert(e(2), point(960, 4, CurveShape::Square));
    content.events.insert(e(3), point(1920, 0, CurveShape::Square));
    let values: Vec<i32> = content.curved(10).iter().map(|(_, _, message)| message.value()).collect();
    assert_eq!(values, vec![1, 2, 3, 4], "once each on the way up, then held");
}

#[test]
fn a_chase_is_all_of_it_until_one_is_turned_off_and_an_item_carries_it_to_its_player() {
    use crate::{Chase, ChaseAction, Chased};
    let all = Chase::default();
    assert!(Chased::ALL.iter().all(|what| all.has(*what)));
    let some = Chase {
        notes: false,
        bend: false,
        ..all
    };
    let turned: Vec<ChaseAction> = all.actions_to(&some).collect();
    assert_eq!(turned.len(), 2);
    assert_eq!(turned.iter().fold(all, |chase, action| chase.apply(action)), some);
    assert_eq!(some.actions_to(&some).count(), 0);
    let mut data = item::KindData::new();
    all.write_into(&mut data);
    assert!(data.is_empty(), "nothing said is all of it");
    some.write_into(&mut data);
    assert_eq!(Chase::of(&data), some);
    assert_eq!(serde_json::from_str::<Chase>("{}").unwrap(), all, "a project from before it");
}

#[test]
fn a_note_recorded_to_the_grid_goes_back_where_it_was_played() {
    // The second was played 30 early and let go 50 late; the rest on the grid.
    let mut recorded = content();
    recorded.mark_played(n(2), Some((-30, 50)));
    let read = MidiItem::from_data(&recorded.write_into(&KindData::new())).unwrap();
    assert_eq!(read.played(n(2)), Some((-30, 50)), "it's in the item");
    let every = || Target::from(all());
    let restore = MidiItemAction::RestorePlayed { id: ID, notes: every() };

    let back = read.apply(&restore).unwrap();
    assert_eq!((back.notes[&n(2)].start, back.notes[&n(2)].end()), (930, 1970));
    assert_eq!(back.notes[&n(1)], read.notes[&n(1)]);
    assert_eq!(back.played(n(2)), None, "it's where it was played");
    assert_eq!(back.apply(&restore), Err(MidiItemError::NothingPlayed));

    // To another grid and back: still where it was played.
    let coarser = read
        .apply(&MidiItemAction::Quantize {
            id: ID,
            notes: every(),
            grid: 1920,
            offset: 0,
            strength: 1.0,
            ends: false,
        })
        .unwrap();
    assert_ne!(coarser.notes[&n(2)].start, 960);
    let back = coarser.apply(&restore).unwrap();
    assert_eq!((back.notes[&n(2)].start, back.notes[&n(2)].end()), (930, 1970));

    // Forgetting leaves it where it's written, for good.
    let forget = MidiItemAction::ForgetPlayed { id: ID, notes: every() };
    let kept = read.apply(&forget).unwrap();
    assert_eq!((kept.notes[&n(2)], kept.played(n(2))), (read.notes[&n(2)], None));
}
