//! Notation on a note and in an item: every action, every refusal, and
//! that it survives every edit that keeps its note.

extern crate std;

use std::{string::ToString, vec, vec::Vec};

use item::{ItemAction, Items};
use proptest::prelude::*;
use spelling::Interval;
use tempo_map::TempoMap;
use track::TrackId;

use super::*;

const ID: ItemId = ItemId(1);

fn n(id: u64) -> NoteId {
    NoteId(id)
}

fn sp(text: &str) -> Spelling {
    Spelling::parse(text).unwrap()
}

/// C#4 (spelt Db), E4, G#4 (spelt), and a staccato and a custom event on the Db.
fn content() -> MidiItem {
    let mut content = MidiItem::new();
    content.notes.insert(
        n(1),
        Note {
            spelling: Some(sp("Db")),
            ..Note::new(0, 960, 61, 100)
        },
    );
    content.notes.insert(n(2), Note::new(960, 960, 64, 100));
    content.notes.insert(
        n(3),
        Note {
            spelling: Some(sp("G#")),
            ..Note::new(1920, 960, 68, 100)
        },
    );
    content.notation.insert(
        n(1),
        vec![
            Notation::new(NotationKind::Articulation, "staccato"),
            Notation::custom("keyflow.push", ["8"]),
        ],
    );
    content
}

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

fn spelt(content: &MidiItem, id: u64) -> Option<std::string::String> {
    content.notes[&n(id)].spelling.map(|s| s.to_string())
}

#[test]
fn a_note_line_shows_its_spelling() {
    let data = content().write_into(&KindData::new());
    assert_eq!(data["note:1"], KindValue::Text("0 960 61 100 0 0 64 Db".into()));
    assert_eq!(
        data["note:2"],
        KindValue::Text("960 960 64 100 0 0 64".into()),
        "no spelling, nothing written"
    );
    assert_eq!(
        data["notation:1"],
        KindValue::Text("articulation staccato | custom keyflow.push 8".into())
    );
    assert!(!data.contains_key("notation:2"));
    assert_eq!(MidiItem::from_data(&data), Some(content()));
}

#[test]
fn an_item_stored_before_notation_still_loads() {
    let mut old = KindData::new();
    old.insert("length".into(), KindValue::Number(0.0));
    old.insert("note:1".into(), KindValue::Text("0 960 61 100 0 0 64".into()));
    old.insert(
        "event:1".into(),
        KindValue::Text("0 text 15 NOTE 0 61 articulation staccato".into()),
    );
    let read = MidiItem::from_data(&old).unwrap();
    assert_eq!(read.notes[&n(1)].spelling, None);
    assert!(read.notation.is_empty());
    assert_eq!(read.write_into(&KindData::new()), old, "and writes back as it was");
}

#[test]
fn a_spelling_that_doesnt_name_its_note_doesnt_load() {
    let mut data = content().write_into(&KindData::new());
    data.insert("note:2".into(), KindValue::Text("960 960 64 100 0 0 64 Db".into()));
    assert_eq!(MidiItem::from_data(&data), None);
    data.insert("note:2".into(), KindValue::Text("960 960 64 100 0 0 64 Q".into()));
    assert_eq!(MidiItem::from_data(&data), None);
}

#[test]
fn notation_on_a_note_thats_gone_doesnt_check() {
    let mut content = content();
    content.notation.insert(n(9), vec![Notation::new(NotationKind::Dynamic, "mf")]);
    assert_eq!(content.check(), Err(MidiItemError::NoSuchNote { note: n(9) }));
}

#[test]
fn set_note_spelling() {
    let next = after(MidiItemAction::SetNoteSpelling {
        id: ID,
        note: n(2),
        spelling: sp("Fb"),
    });
    assert_eq!(spelt(&next, 2).as_deref(), Some("Fb"));
    let next = after(MidiItemAction::SetNoteSpelling {
        id: ID,
        note: n(1),
        spelling: sp("C#"),
    });
    assert_eq!(spelt(&next, 1).as_deref(), Some("C#"), "C# and Db: one pitch, the person's choice");
}

#[test]
fn set_note_spelling_is_refused_when_it_names_another_pitch_or_no_note() {
    assert_eq!(
        refused(MidiItemAction::SetNoteSpelling {
            id: ID,
            note: n(2),
            spelling: sp("F")
        }),
        MidiItemError::WrongSpelling
    );
    assert_eq!(
        refused(MidiItemAction::SetNoteSpelling {
            id: ID,
            note: n(9),
            spelling: sp("C")
        }),
        MidiItemError::NoSuchNote { note: n(9) }
    );
    assert_eq!(
        refused(MidiItemAction::SetNoteSpelling {
            id: ItemId(2),
            note: n(1),
            spelling: sp("C#")
        }),
        MidiItemError::NotMidi { id: ItemId(2) }
    );
}

#[test]
fn clear_note_spelling() {
    let next = after(MidiItemAction::ClearNoteSpelling {
        id: ID,
        notes: vec![n(1), n(2)].into(),
    });
    assert_eq!(
        (spelt(&next, 1), spelt(&next, 2), spelt(&next, 3).as_deref()),
        (None, None, Some("G#"))
    );
    assert_eq!(
        refused(MidiItemAction::ClearNoteSpelling {
            id: ID,
            notes: vec![n(9)].into()
        }),
        MidiItemError::NoSuchNote { note: n(9) }
    );
}

#[test]
fn set_add_and_clear_note_notation() {
    let fingering = Notation::new(NotationKind::Fingering, "3");
    let next = after(MidiItemAction::SetNoteNotation {
        id: ID,
        note: n(2),
        notation: vec![fingering.clone()],
    });
    assert_eq!(next.notation[&n(2)], std::slice::from_ref(&fingering));
    let next = after(MidiItemAction::SetNoteNotation {
        id: ID,
        note: n(1),
        notation: vec![],
    });
    assert!(!next.notation.contains_key(&n(1)), "an empty list clears");
    let text = Notation::new(NotationKind::Text, "let ring | soft");
    let next = after(MidiItemAction::AddNoteNotation {
        id: ID,
        note: n(1),
        notation: text.clone(),
    });
    assert_eq!(next.notation[&n(1)].last(), Some(&text));
    assert_eq!(next.notation[&n(1)].len(), 3);
    let next = after(MidiItemAction::ClearNoteNotation {
        id: ID,
        notes: vec![n(1), n(2)].into(),
    });
    assert!(next.notation.is_empty());
}

#[test]
fn note_notation_is_refused_without_a_name_or_a_note() {
    let empty = Notation::new(NotationKind::Custom, "");
    assert_eq!(
        refused(MidiItemAction::AddNoteNotation {
            id: ID,
            note: n(1),
            notation: empty.clone()
        }),
        MidiItemError::EmptyNotation
    );
    assert_eq!(
        refused(MidiItemAction::SetNoteNotation {
            id: ID,
            note: n(1),
            notation: vec![empty]
        }),
        MidiItemError::EmptyNotation
    );
    let mf = Notation::new(NotationKind::Dynamic, "mf");
    assert_eq!(
        refused(MidiItemAction::AddNoteNotation {
            id: ID,
            note: n(9),
            notation: mf.clone()
        }),
        MidiItemError::NoSuchNote { note: n(9) }
    );
    assert_eq!(
        refused(MidiItemAction::SetNoteNotation {
            id: ID,
            note: n(9),
            notation: vec![mf]
        }),
        MidiItemError::NoSuchNote { note: n(9) }
    );
    assert_eq!(
        refused(MidiItemAction::ClearNoteNotation {
            id: ID,
            notes: vec![n(9)].into()
        }),
        MidiItemError::NoSuchNote { note: n(9) }
    );
}

#[test]
fn item_notation_is_an_event_at_a_place() {
    let coda = Notation::custom("keyflow.cue", ["keys", "To Coda"]);
    let event = Event {
        at: 1920,
        body: Body::Notation { notation: coda.clone() },
    };
    assert_eq!(event.encode(), "1920 notation custom keyflow.cue keys To%20Coda");
    assert_eq!(Event::decode(&event.encode()), Some(event.clone()));
    let next = after(MidiItemAction::AddEvents {
        id: ID,
        events: vec![NewEvent {
            id: EventId(5),
            event: event.clone(),
        }],
    });
    assert_eq!(next.events[&EventId(5)], event);
    let blank = Event {
        at: 0,
        body: Body::Notation {
            notation: Notation::new(NotationKind::Text, ""),
        },
    };
    assert_eq!(
        refused(MidiItemAction::AddEvents {
            id: ID,
            events: vec![NewEvent {
                id: EventId(5),
                event: blank.clone()
            }]
        }),
        MidiItemError::EmptyNotation
    );
    assert_eq!(Event::decode("0 notation sideways x"), None, "an unknown kind doesn't read");
}

#[test]
fn notation_survives_every_edit_that_keeps_its_note() {
    let keeps = |action: MidiItemAction| {
        let next = after(action.clone());
        assert_eq!(next.notation[&n(1)], content().notation[&n(1)], "{action:?}");
        next
    };
    let moved = keeps(MidiItemAction::MoveNotes {
        id: ID,
        notes: vec![n(1)].into(),
        ticks: 480,
        semitones: 0,
    });
    assert_eq!((moved.notes[&n(1)].start, spelt(&moved, 1).as_deref()), (480, Some("Db")));
    let resized = keeps(MidiItemAction::ResizeNote {
        id: ID,
        note: n(1),
        start: 0,
        length: 100,
    });
    assert_eq!(spelt(&resized, 1).as_deref(), Some("Db"));
    let louder = keeps(MidiItemAction::SetVelocity {
        id: ID,
        notes: vec![n(1)].into(),
        velocity: 20,
    });
    assert_eq!(spelt(&louder, 1).as_deref(), Some("Db"));
    keeps(MidiItemAction::NudgeVelocity {
        id: ID,
        notes: vec![n(1)].into(),
        by: 5,
    });
    keeps(MidiItemAction::Quantize {
        id: ID,
        notes: vec![n(1)].into(),
        grid: 240,
        offset: 0,
        strength: 1.0,
        ends: true,
    });
    keeps(MidiItemAction::Humanize {
        id: ID,
        notes: vec![n(1)].into(),
        timing: 10,
        velocity: 5,
        seed: 3,
    });
    keeps(MidiItemAction::SetNotesMuted {
        id: ID,
        notes: vec![n(1)].into(),
        muted: true,
    });
    keeps(MidiItemAction::SetNotesChannel {
        id: ID,
        notes: vec![n(1)].into(),
        channel: 3,
    });
    let split = keeps(MidiItemAction::SplitNote {
        id: ID,
        note: n(1),
        at: 480,
        new_id: n(8),
    });
    assert_eq!(spelt(&split, 8).as_deref(), Some("Db"), "both halves are one pitch, one spelling");
    assert!(!split.notation.contains_key(&n(8)), "the articulation stays on the attack");
    let gone = after(MidiItemAction::RemoveNotes {
        id: ID,
        notes: vec![n(1)].into(),
    });
    assert!(gone.notation.is_empty(), "notation goes with its note");
}

#[test]
fn joining_two_notes_keeps_both_notations() {
    let mut content = content();
    content.notes.insert(n(4), Note::new(960, 960, 61, 100));
    content.notation.insert(
        n(4),
        vec![
            Notation::new(NotationKind::Ornament, "trill"),
            Notation::new(NotationKind::Articulation, "staccato"),
        ],
    );
    let joined = content
        .apply(&MidiItemAction::JoinNotes {
            id: ID,
            first: n(1),
            second: n(4),
        })
        .unwrap();
    let names: Vec<&str> = joined.notation[&n(1)].iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        ["staccato", "keyflow.push", "trill"],
        "the second's after the first's, once each"
    );
}

#[test]
fn transposing_respells_by_the_interval() {
    let up = after(MidiItemAction::TransposeNotes {
        id: ID,
        notes: vec![n(1), n(2), n(3)].into(),
        semitones: 4,
    });
    assert_eq!(
        (spelt(&up, 1).as_deref(), spelt(&up, 2), spelt(&up, 3).as_deref()),
        (Some("F"), None, Some("B#"))
    );
    let moved = after(MidiItemAction::MoveNotes {
        id: ID,
        notes: vec![n(3)].into(),
        ticks: 0,
        semitones: -1,
    });
    assert_eq!(
        spelt(&moved, 3).as_deref(),
        Some("F##"),
        "a semitone alone is a minor second: G# down one is F##"
    );
    let chromatic = after(MidiItemAction::TransposeNotesByInterval {
        id: ID,
        notes: vec![n(3)].into(),
        interval: Interval::new(0, -1),
    });
    assert_eq!(
        spelt(&chromatic, 3).as_deref(),
        Some("G"),
        "the same letter, a semitone down, named exactly"
    );
    let dim_fourth = Interval::new(3, 4);
    let exact = after(MidiItemAction::TransposeNotesByInterval {
        id: ID,
        notes: vec![n(1)].into(),
        interval: dim_fourth,
    });
    assert_eq!((exact.notes[&n(1)].pitch, spelt(&exact, 1).as_deref()), (65, Some("Gbb")));
    assert_eq!(
        refused(MidiItemAction::TransposeNotesByInterval {
            id: ID,
            notes: vec![n(1)].into(),
            interval: Interval::new(40, 70)
        }),
        MidiItemError::PitchOutOfRange
    );
}

#[test]
fn a_note_set_whole_carries_its_own_spelling() {
    let value = Note {
        spelling: Some(sp("E#")),
        ..Note::new(0, 960, 65, 90)
    };
    let next = after(MidiItemAction::SetNote { id: ID, note: n(2), value });
    assert_eq!(spelt(&next, 2).as_deref(), Some("E#"));
    let wrong = Note {
        spelling: Some(sp("E")),
        ..value
    };
    assert_eq!(
        refused(MidiItemAction::SetNote {
            id: ID,
            note: n(2),
            value: wrong
        }),
        MidiItemError::WrongSpelling
    );
    assert_eq!(
        refused(MidiItemAction::AddNotes {
            id: ID,
            notes: vec![NewNote { id: n(7), note: wrong }]
        }),
        MidiItemError::WrongSpelling
    );
}

#[test]
fn notation_actions_read_as_json() {
    let action: MidiItemAction = serde_json::from_str(r#"{"action": "set_note_spelling", "id": 1, "note": 2, "spelling": "Fb"}"#).unwrap();
    assert_eq!(
        action,
        MidiItemAction::SetNoteSpelling {
            id: ID,
            note: n(2),
            spelling: sp("Fb")
        }
    );
    let action: MidiItemAction = serde_json::from_str(
        r#"{"action": "add_note_notation", "id": 1, "note": 2, "notation": {"kind": "custom", "name": "mytool.voice", "values": ["2"]}}"#,
    )
    .unwrap();
    assert_eq!(
        action,
        MidiItemAction::AddNoteNotation {
            id: ID,
            note: n(2),
            notation: Notation::custom("mytool.voice", ["2"])
        }
    );
    let note: Note = serde_json::from_str(r#"{"start": 0, "length": 1, "pitch": 61, "velocity": 1, "spelling": "C#"}"#).unwrap();
    assert_eq!(note.spelling, Some(sp("C#")));
}

proptest! {
    /// Any words, any kind: written and read back the same.
    #[test]
    fn notation_reads_back_from_its_field(name in "\\PC{1,12}", values in proptest::collection::vec("\\PC{0,8}", 0..4), kind in 0usize..6) {
        let kinds = [NotationKind::Articulation, NotationKind::Ornament, NotationKind::Dynamic, NotationKind::Text, NotationKind::Fingering, NotationKind::Custom];
        let one = Notation { kind: kinds[kind], name, values };
        let list = vec![one.clone(), Notation::new(NotationKind::Dynamic, "p")];
        prop_assert_eq!(decode_notation(&encode_notation(&list)), Some(list));
        prop_assert_eq!(Notation::decode(&one.encode()), Some(one));
    }
}

#[test]
fn copy_notes_copies_them_whole_with_new_ids_counting_up() {
    let next = after(MidiItemAction::CopyNotes {
        id: ID,
        notes: vec![n(1), n(2)].into(),
        ticks: 3840,
        semitones: 0,
        first: n(10),
    });
    assert_eq!(next.notes.len(), 5);
    let copy = next.notes[&n(10)];
    assert_eq!(
        (copy.start, copy.length, copy.pitch, copy.spelling),
        (3840, 960, 61, Some(sp("Db")))
    );
    assert_eq!(next.notes[&n(11)].start, 4800);
    assert_eq!(
        next.notation.get(&n(10)),
        content().notation.get(&n(1)),
        "the copy keeps its notation"
    );
    assert_eq!(next.notes[&n(1)], content().notes[&n(1)], "the original stays");
}

#[test]
fn copy_notes_moves_a_spelling_by_the_interval() {
    let next = after(MidiItemAction::CopyNotes {
        id: ID,
        notes: vec![n(1)].into(),
        ticks: 0,
        semitones: 4,
        first: n(10),
    });
    assert_eq!((next.notes[&n(10)].pitch, next.notes[&n(10)].spelling), (65, Some(sp("F"))));
}

#[test]
fn copy_notes_is_refused_onto_a_taken_id_before_the_content_or_out_of_range() {
    let copy = |notes: Vec<NoteId>, ticks, semitones, first| MidiItemAction::CopyNotes {
        id: ID,
        notes: notes.into(),
        ticks,
        semitones,
        first,
    };
    assert_eq!(refused(copy(vec![n(1)], 0, 0, n(3))), MidiItemError::NoteExists { note: n(3) });
    assert_eq!(refused(copy(vec![n(1)], -1, 0, n(10))), MidiItemError::BeforeTheContent);
    assert_eq!(refused(copy(vec![n(3)], 0, 60, n(10))), MidiItemError::PitchOutOfRange);
    assert_eq!(refused(copy(vec![n(9)], 0, 0, n(10))), MidiItemError::NoSuchNote { note: n(9) });
}

#[test]
fn respell_notes_writes_each_with_sharps_or_flats() {
    let sharps = after(MidiItemAction::RespellNotes {
        id: ID,
        notes: vec![n(1), n(2), n(3)].into(),
        sharps: true,
    });
    let spelt: Vec<_> = sharps.notes.values().map(|note| note.spelling.map(|s| s.to_string())).collect();
    assert_eq!(spelt, [Some("C#".into()), Some("E".into()), Some("G#".into())]);
    let flats = after(MidiItemAction::RespellNotes {
        id: ID,
        notes: vec![n(3)].into(),
        sharps: false,
    });
    assert_eq!(flats.notes[&n(3)].spelling, Some(sp("Ab")));
}

#[test]
fn respell_notes_is_refused_for_a_missing_note() {
    assert_eq!(
        refused(MidiItemAction::RespellNotes {
            id: ID,
            notes: vec![n(7)].into(),
            sharps: true
        }),
        MidiItemError::NoSuchNote { note: n(7) }
    );
}

#[test]
fn how_a_note_is_written_is_kept_apart_from_how_it_sounds() {
    let plain = content().written(n(2)).unwrap();
    assert_eq!((plain.start, plain.length, plain.voice, plain.staff), (960, 960, 1, None));
    let both = || Target::from(vec![n(1), n(2)]);
    let voiced = after(MidiItemAction::SetNotesVoice {
        id: ID,
        notes: both(),
        voice: 2,
    });
    let written = voiced
        .apply(&MidiItemAction::SetNotesWritten {
            id: ID,
            notes: both(),
            length: Some(1920),
            later: 0,
        })
        .unwrap();
    let written = written
        .apply(&MidiItemAction::SetNotesStaff {
            id: ID,
            notes: both(),
            staff: Some(2),
        })
        .unwrap();
    assert_eq!(written.notes, content().notes, "what's played is as it was");
    let read = MidiItem::from_data(&written.write_into(&KindData::new())).unwrap();
    let one = read.written(n(1)).unwrap();
    assert_eq!((one.start, one.length, one.voice, one.staff), (0, 1920, 2, Some(2)));
    assert_eq!(one.marks, [Mark::Articulation(Articulation::Staccato)]);
    assert!(
        read.notation[&n(1)].contains(&Notation::custom("keyflow.push", ["8"])),
        "a tool's own word is kept"
    );

    // Back to as it's played: nothing left over on a note that had nothing.
    let mut back = read;
    for action in [
        MidiItemAction::SetNotesVoice {
            id: ID,
            notes: both(),
            voice: 1,
        },
        MidiItemAction::SetNotesStaff {
            id: ID,
            notes: both(),
            staff: None,
        },
        MidiItemAction::SetNotesWritten {
            id: ID,
            notes: both(),
            length: None,
            later: 0,
        },
    ] {
        back = back.apply(&action).unwrap();
    }
    assert_eq!(back.notation, content().notation);
}

#[test]
fn a_mark_goes_on_every_note_or_off_every_one_and_a_dynamic_replaces_the_last() {
    let mark = |mark: Mark, on: Option<bool>| MidiItemAction::MarkNotes {
        id: ID,
        notes: vec![n(1), n(2)].into(),
        mark,
        on,
    };
    let staccato = Mark::Articulation(Articulation::Staccato);
    let marks = |content: &MidiItem, note: u64| content.written(n(note)).unwrap().marks;
    // One of the two has it: both get it, once.
    let on = after(mark(staccato, None));
    assert_eq!((marks(&on, 1), marks(&on, 2)), (vec![staccato], vec![staccato]));
    let off = on.apply(&mark(staccato, None)).unwrap();
    assert!(marks(&off, 1).is_empty() && marks(&off, 2).is_empty());
    let soft = on.apply(&mark(Mark::Dynamic(Dynamic::Pp), None)).unwrap();
    let loud = soft.apply(&mark(Mark::Dynamic(Dynamic::Ff), None)).unwrap();
    assert_eq!(marks(&loud, 2), [staccato, Mark::Dynamic(Dynamic::Ff)]);
}

#[test]
fn a_voice_a_staff_or_a_length_there_isnt_is_refused() {
    let notes = || Target::from(vec![n(2)]);
    for voice in [0, 5] {
        let action = MidiItemAction::SetNotesVoice {
            id: ID,
            notes: notes(),
            voice,
        };
        assert_eq!(refused(action), MidiItemError::NoSuchVoice);
    }
    let staff = MidiItemAction::SetNotesStaff {
        id: ID,
        notes: notes(),
        staff: Some(3),
    };
    assert_eq!(refused(staff), MidiItemError::NoSuchStaff);
    let written = |length, later| MidiItemAction::SetNotesWritten {
        id: ID,
        notes: notes(),
        length,
        later,
    };
    assert_eq!(refused(written(Some(0), 0)), MidiItemError::TooShort);
    assert_eq!(refused(written(None, -961)), MidiItemError::BeforeTheContent);
}
