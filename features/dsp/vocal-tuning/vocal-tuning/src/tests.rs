extern crate std;

use alloc::string::ToString;
use alloc::vec;
use alloc::vec::Vec;

use audio_item::AudioItem;
use item::{Item, ItemAction, ItemId, Items, KindValue};
use track::TrackId;

use crate::*;

const ID: ItemId = ItemId(1);

fn note(id: u32, start: f64, end: f64, sung: f64) -> Note {
    Note {
        id: NoteId(id),
        start,
        end,
        sung,
        confidence: 0.95,
        edit: NoteEdit::NONE,
    }
}

fn sung() -> Vec<Note> {
    vec![note(1, 0.5, 1.0, 57.2), note(2, 1.0, 1.4, 59.0), note(3, 2.0, 3.0, 60.9)]
}

fn items(notes: Vec<Note>) -> Items {
    let mut take = AudioItem::new("lead.wav").item(ID, TrackId(1), 4.0, 4.0);
    take.data = Tuning { notes, bypass: false }.write_into(&take.data);
    Items::from_items([
        take,
        AudioItem::new("harmony.wav").item(ItemId(2), TrackId(1), 0.0, 1.0),
        Item::new(ItemId(3), TrackId(1), "cue", 0.0, 1.0),
    ])
}

fn after(action: TuningAction) -> Result<Tuning, TuningError> {
    let ItemAction::SetItemData { id, data } = action.to_item_action(&items(sung()), |_| None)? else {
        panic!("a tuning is written as item data")
    };
    assert_eq!(id, ID);
    assert_eq!(
        AudioItem::from_data(&data).unwrap().source.0,
        "lead.wav",
        "the item's own fields stay"
    );
    Ok(Tuning::from_data(&data).unwrap_or_default())
}

fn edit_of(tuning: &Tuning, id: u32) -> NoteEdit {
    tuning.note(NoteId(id)).unwrap().edit
}

#[test]
fn a_note_is_a_line_and_says_only_whats_asked_of_it() {
    let tuning = after(TuningAction::MoveTunedNotes {
        id: ID,
        notes: vec![NoteId(1)],
        semitones: -0.2,
    })
    .unwrap();
    let data = tuning.write_into(&item::KindData::new());
    assert_eq!(data["tune:1"], KindValue::Text("0.5 1 57.2 0.95 shift=-0.2".into()));
    assert_eq!(data["tune:2"], KindValue::Text("1 1.4 59 0.95".into()));
    assert_eq!(Tuning::from_data(&data), Some(tuning));
    let newer = item::KindData::from([("tune:4".into(), KindValue::Text("0 1 60 0.9 shift=1 breath=0.5".into()))]);
    assert_eq!(
        Tuning::from_data(&newer).unwrap().notes[0].edit.shift,
        1.0,
        "a newer version's field is passed over"
    );
}

#[test]
fn notes_two_people_made_on_top_of_each_other_keep_the_first() {
    let clash = Tuning {
        notes: vec![note(1, 0.0, 1.0, 60.0), note(2, 0.5, 1.5, 61.0), note(3, 1.5, 2.0, 62.0)],
        bypass: false,
    };
    let read = Tuning::from_data(&clash.write_into(&item::KindData::new())).unwrap();
    assert_eq!(read.notes.iter().map(|n| n.id.0).collect::<Vec<_>>(), [1, 3]);
}

/// Whether each note plays from and to these seconds.
fn plays(tuning: &Tuning, wanted: &[(f64, f64)]) -> bool {
    let close = |(note, (from, to)): (&Note, &(f64, f64))| (note.plays().0 - from).abs() < 1e-4 && (note.plays().1 - to).abs() < 1e-4;
    tuning.notes.len() == wanted.len() && tuning.notes.iter().zip(wanted).all(close)
}

/// Each edit was allowed where it was made: only both together play a note
/// over the next.
#[test]
fn notes_two_people_stretched_into_each_other_are_played_one_after_the_other() {
    type Span = (f64, f64);
    // Each note where it's sung, and where it's asked to play.
    let read = |notes: [(Span, Span); 2]| {
        let notes = (1..).zip(notes).map(|(id, ((start, end), (from, to)))| Note {
            edit: NoteEdit {
                start: from - start,
                end: to - end,
                ..NoteEdit::NONE
            },
            ..note(id, start, end, 60.0)
        });
        let clash = Tuning {
            notes: notes.collect(),
            bypass: false,
        };
        Tuning::from_data(&clash.write_into(&item::KindData::new())).unwrap()
    };
    let halfway = read([((1.0, 2.0), (1.0, 2.7)), ((3.0, 4.0), (2.3, 4.0))]);
    assert!(plays(&halfway, &[(1.0, 2.5), (2.5, 4.0)]), "{halfway:?}");
    let moved = TuningAction::SetTunedTime {
        id: ID,
        note: NoteId(2),
        start: 2.6,
        end: 4.0,
    };
    assert!(moved.apply(&halfway).is_ok(), "and can be moved again");
    let given_way = read([((1.0, 2.0), (1.0, 2.3)), ((2.0, 3.0), (2.0, 3.0))]);
    assert!(plays(&given_way, &[(1.0, 2.3), (2.3, 3.0)]), "{given_way:?}");
    let shortest = read([((1.0, 4.5), (1.0, 4.98)), ((4.5, 5.0), (4.5, 5.0))]);
    assert!(plays(&shortest, &[(1.0, 4.98), (4.98, 5.0)]), "room to the hair: {shortest:?}");
    let crossed = read([((1.0, 1.2), (1.7, 1.9)), ((2.0, 3.0), (1.25, 2.25))]);
    assert!(plays(&crossed, &[(1.0, 1.2), (2.0, 3.0)]), "{crossed:?}");
}

#[test]
fn pitch_moves_from_where_it_is_and_no_further_than_two_octaves() {
    let moved = after(TuningAction::MoveTunedNotes {
        id: ID,
        notes: vec![],
        semitones: 2.0,
    })
    .unwrap();
    assert!(
        moved.notes.iter().all(|note| note.edit.shift == 2.0),
        "no notes named is every note"
    );
    let set = after(TuningAction::SetTunedPitch {
        id: ID,
        note: NoteId(3),
        pitch: 60.0,
    })
    .unwrap();
    assert!((set.note(NoteId(3)).unwrap().pitch() - 60.0).abs() < 1e-9);
    assert_eq!(
        after(TuningAction::MoveTunedNotes {
            id: ID,
            notes: vec![],
            semitones: 25.0
        }),
        Err(TuningError::ShiftOutOfRange { semitones: 25.0 })
    );
    assert_eq!(
        after(TuningAction::MoveTunedNotes {
            id: ID,
            notes: vec![NoteId(9)],
            semitones: 1.0
        }),
        Err(TuningError::NoSuchNote { note: NoteId(9) })
    );
}

#[test]
fn a_snap_goes_as_far_as_its_strength_and_leaves_whats_near() {
    let c_major = Scale::new(0, ScaleKind::Major);
    let full = Snap {
        scale: c_major,
        strength: 1.0,
        within: 5.0,
        drift: 0.5,
        vibrato: 0.8,
    };
    let tuned = after(TuningAction::SnapTunedNotes {
        id: ID,
        notes: vec![],
        snap: full,
        doubtful: true,
    })
    .unwrap();
    assert!((edit_of(&tuned, 1).shift + 0.2).abs() < 1e-9);
    assert_eq!(
        (edit_of(&tuned, 2).shift, edit_of(&tuned, 2).drift),
        (0.0, 1.0),
        "in tune already: left alone"
    );
    assert!(
        (edit_of(&tuned, 3).shift + 0.9).abs() < 1e-9,
        "C is nearer than D in C major: {:?}",
        edit_of(&tuned, 3)
    );
    let half = after(TuningAction::SnapTunedNotes {
        id: ID,
        notes: vec![NoteId(1)],
        snap: Snap { strength: 0.5, ..full },
        doubtful: true,
    })
    .unwrap();
    assert!((edit_of(&half, 1).shift + 0.1).abs() < 1e-9);
    assert!(edit_of(&half, 3).is_none());
    assert_eq!(
        after(TuningAction::SnapTunedNotes {
            id: ID,
            notes: vec![],
            snap: Snap { strength: 1.5, ..full },
            doubtful: true
        }),
        Err(TuningError::BadSnap)
    );
}

#[test]
fn a_snap_twice_is_a_snap_once() {
    let snap = TuningAction::SnapTunedNotes {
        id: ID,
        notes: vec![],
        snap: Snap::NATURAL,
        doubtful: true,
    };
    let once = after(snap.clone()).unwrap();
    assert_eq!(snap.apply(&once), Ok(once));
}

#[test]
fn a_proposal_says_what_it_doubts() {
    let scale = Scale::new(0, ScaleKind::Major);
    let snap = Snap::natural(scale);
    let notes = [
        note(1, 0.0, 1.0, 57.1),
        note(2, 1.0, 2.0, 61.05),
        note(3, 2.0, 3.0, 64.46),
        note(4, 3.0, 3.05, 60.0),
        Note {
            confidence: 0.6,
            ..note(5, 4.0, 5.0, 60.1)
        },
    ];
    let doubts: Vec<_> = propose(&notes, &snap).iter().map(|proposed| proposed.doubt).collect();
    assert_eq!(
        doubts,
        [
            None,
            Some(Doubt::OutsideScale),
            Some(Doubt::BetweenNotes),
            Some(Doubt::Short),
            Some(Doubt::Unsure)
        ]
    );
    let first = propose(&notes, &snap)[0];
    assert_eq!(first.place, 57);
    assert!((first.off - 10.0).abs() < 1e-6 && (first.edit.shift + 0.08).abs() < 1e-9);
}

#[test]
fn drift_vibrato_formant_and_gain_are_set_within_their_ranges() {
    use TuningAction::*;
    let two = vec![NoteId(1), NoteId(2)];
    assert_eq!(
        edit_of(
            &after(SetTunedDrift {
                id: ID,
                notes: two.clone(),
                amount: 0.0
            })
            .unwrap(),
            2
        )
        .drift,
        0.0
    );
    assert_eq!(
        edit_of(
            &after(SetTunedVibrato {
                id: ID,
                notes: two.clone(),
                amount: 1.5
            })
            .unwrap(),
            1
        )
        .vibrato,
        1.5
    );
    assert_eq!(
        edit_of(
            &after(SetTunedFormant {
                id: ID,
                notes: two.clone(),
                semitones: -2.0
            })
            .unwrap(),
            1
        )
        .formant,
        -2.0
    );
    assert_eq!(
        edit_of(
            &after(SetTunedGain {
                id: ID,
                notes: two.clone(),
                gain: 3.0
            })
            .unwrap(),
            1
        )
        .gain,
        3.0
    );
    assert_eq!(
        after(SetTunedDrift {
            id: ID,
            notes: vec![],
            amount: 2.1
        }),
        Err(TuningError::AmountOutOfRange { amount: 2.1 })
    );
    assert_eq!(
        after(SetTunedVibrato {
            id: ID,
            notes: vec![],
            amount: -0.1
        }),
        Err(TuningError::AmountOutOfRange { amount: -0.1 })
    );
    assert_eq!(
        after(SetTunedFormant {
            id: ID,
            notes: vec![],
            semitones: 13.0
        }),
        Err(TuningError::FormantOutOfRange { semitones: 13.0 })
    );
    assert_eq!(
        after(SetTunedGain {
            id: ID,
            notes: vec![],
            gain: 13.0
        }),
        Err(TuningError::GainOutOfRange { gain: 13.0 })
    );
}

#[test]
fn a_note_moves_in_time_between_its_neighbours() {
    let set = |note, start, end| {
        after(TuningAction::SetTunedTime {
            id: ID,
            note: NoteId(note),
            start,
            end,
        })
    };
    let moved = set(3, 1.8, 3.2).unwrap();
    let (from, to) = moved.note(NoteId(3)).unwrap().plays();
    assert!((from - 1.8).abs() < 1e-9 && (to - 3.2).abs() < 1e-9);
    assert_eq!(set(3, 1.3, 3.0), Err(TuningError::NotesOverlap { note: NoteId(3) }));
    assert_eq!(set(1, 0.5, 1.1), Err(TuningError::NotesOverlap { note: NoteId(1) }));
    assert_eq!(set(3, 2.0, 4.0), Err(TuningError::MovedTooFar { note: NoteId(3) }));
    assert_eq!(
        set(1, 0.5, 0.51),
        Err(TuningError::NotesOverlap { note: NoteId(1) }),
        "too short to be a note"
    );
}

#[test]
fn a_split_plays_the_same_and_a_join_undoes_it() {
    let moved = after(TuningAction::SetTunedTime {
        id: ID,
        note: NoteId(3),
        start: 2.0,
        end: 3.5,
    })
    .unwrap();
    let cut = TuningAction::SplitTunedNote {
        id: ID,
        note: NoteId(3),
        at: 2.5,
        sung: Some((60.8, 61.0)),
    }
    .apply(&moved)
    .unwrap();
    assert_eq!(cut.notes.len(), 4);
    let (left, right) = (cut.notes[2], cut.notes[3]);
    assert_eq!(left.id, NoteId(3));
    assert!(moved.note(right.id).is_none(), "a number of its own");
    assert_eq!(
        (left.plays(), right.plays()),
        ((2.0, 2.75), (2.75, 3.5)),
        "cut where that moment plays"
    );
    assert_eq!((left.sung, right.sung), (60.8, 61.0));
    let whole = TuningAction::JoinTunedNotes {
        id: ID,
        notes: vec![NoteId(3), right.id],
    }
    .apply(&cut)
    .unwrap();
    assert_eq!(whole.notes.len(), 3);
    assert_eq!(whole.notes[2].plays(), (2.0, 3.5));
    assert!((whole.notes[2].sung - 60.9).abs() < 1e-9);
    let split = |at| {
        after(TuningAction::SplitTunedNote {
            id: ID,
            note: NoteId(3),
            at,
            sung: None,
        })
    };
    assert_eq!(split(3.5), Err(TuningError::SplitOutside { note: NoteId(3) }));
    assert_eq!(
        after(TuningAction::JoinTunedNotes {
            id: ID,
            notes: vec![NoteId(1), NoteId(3)]
        }),
        Err(TuningError::NotNeighbours)
    );
    assert_eq!(
        after(TuningAction::JoinTunedNotes {
            id: ID,
            notes: vec![NoteId(1)]
        }),
        Err(TuningError::NotNeighbours)
    );
}

#[test]
fn reset_bypass_and_clear() {
    let tuned = after(TuningAction::SnapTunedNotes {
        id: ID,
        notes: vec![],
        snap: Snap::NATURAL,
        doubtful: true,
    })
    .unwrap();
    assert!(tuned.is_heard());
    let before = TuningAction::BypassTuning { id: ID, bypass: true }.apply(&tuned).unwrap();
    assert!(!before.is_heard() && before.notes == tuned.notes, "bypassed, its edits kept");
    assert_eq!(Tuning::from_data(&before.write_into(&item::KindData::new())), Some(before));
    let reset = TuningAction::ResetTunedNotes { id: ID, notes: vec![] }.apply(&tuned).unwrap();
    assert!(!reset.is_heard());
    assert_eq!(after(TuningAction::ClearTuning { id: ID }), Ok(Tuning::default()));
}

#[test]
fn a_note_reset_stays_clear_of_the_neighbour_stretched_into_it() {
    let time = |tuning: &Tuning, note, start, end| {
        TuningAction::SetTunedTime {
            id: ID,
            note: NoteId(note),
            start,
            end,
        }
        .apply(tuning)
    };
    // The edge the first two share dragged from 1 s to 1.2.
    let as_sung = Tuning {
        notes: sung(),
        bypass: false,
    };
    let dragged = time(&time(&as_sung, 2, 1.2, 1.4).unwrap(), 1, 0.5, 1.2).unwrap();
    let reset = |notes: &[u32]| {
        let notes = notes.iter().map(|id| NoteId(*id)).collect();
        TuningAction::ResetTunedNotes { id: ID, notes }.apply(&dragged).unwrap()
    };
    let second = reset(&[2]);
    assert!(plays(&second, &[(0.5, 1.2), (1.2, 1.4), (2.0, 3.0)]), "{second:?}");
    assert!(time(&second, 1, 0.5, 1.1).is_ok(), "and either can be moved again");
    let first = reset(&[1]);
    assert!(plays(&first, &[(0.5, 1.0), (1.2, 1.4), (2.0, 3.0)]), "{first:?}");
    assert_eq!(reset(&[1, 2]), as_sung);
}

/// Two people's splits are merged note by note, by number: two halves with
/// one number would be one note.
#[test]
fn notes_split_by_two_people_at_once_are_two_notes() {
    let split = |note, at| {
        let cut = after(TuningAction::SplitTunedNote {
            id: ID,
            note: NoteId(note),
            at,
            sung: None,
        })
        .unwrap();
        cut.notes.iter().map(|note| note.id).find(|id| id.0 > 3).unwrap()
    };
    let new = [split(1, 0.7), split(2, 1.2), split(3, 2.5)];
    assert!(new[0] != new[1] && new[1] != new[2] && new[0] != new[2], "{new:?}");
    // One split again and again: a new number each time.
    let mut tuning = Tuning {
        notes: vec![note(1, 0.0, 8.0, 60.0)],
        bypass: false,
    };
    for at in [6.0, 5.0, 4.0, 3.0] {
        let again = TuningAction::SplitTunedNote {
            id: ID,
            note: NoteId(1),
            at,
            sung: None,
        };
        tuning = again.apply(&tuning).unwrap();
    }
    let mut ids: Vec<u32> = tuning.notes.iter().map(|note| note.id.0).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 5);
}

/// The take that's heard is tuned; the item's own, and its recording, stay.
#[test]
fn the_take_thats_heard_is_the_one_tuned() {
    use comping::{Choice, Comping, Lane, LaneId};
    let (own, other) = (LaneId(1), LaneId(2));
    let mut item = AudioItem::new("a.wav").item(ID, TrackId(1), 0.0, 4.0);
    item.takes = vec![item::Take::new(
        other,
        0.0,
        AudioItem::new("b.wav").item(ID, TrackId(1), 0.0, 4.0).data,
    )];
    let items = Items::from_items([item.clone()]);
    let takes = Comping::from_parts([Lane::new(own, "1"), Lane::new(other, "2")], None, [], Some(Choice::Lane(other)));
    let on = |action: TuningAction, items: &Items| {
        let action = action.to_item_action(items, |_| Some(&takes)).unwrap();
        items.apply(&action).unwrap()
    };
    let heard = on(TuningAction::SetTunedNotes { id: ID, notes: sung() }, &items);
    let tuned = on(
        TuningAction::SetTunedPitch {
            id: ID,
            note: NoteId(1),
            pitch: 58.0,
        },
        &heard,
    );
    let after = tuned.get(ID).unwrap();
    assert_eq!(after.data, item.data, "the take that isn't heard is as it was");
    let take = &after.take(other).unwrap().data;
    assert_eq!(AudioItem::from_data(take).unwrap().source.0, "b.wav");
    assert!((Tuning::from_data(take).unwrap().note(NoteId(1)).unwrap().pitch() - 58.0).abs() < 1e-9);
}

#[test]
fn only_an_analysed_audio_item_is_tuned() {
    let on = |id| {
        TuningAction::MoveTunedNotes {
            id,
            notes: vec![],
            semitones: 1.0,
        }
        .to_item_action(&items(sung()), |_| None)
        .unwrap_err()
    };
    assert_eq!(on(ItemId(9)), TuningError::NoSuchItem { id: ItemId(9) });
    assert_eq!(on(ItemId(3)), TuningError::NotAudio { id: ItemId(3) });
    assert_eq!(on(ItemId(2)), TuningError::NotAnalysed { id: ItemId(2) });
    let hear = |notes| after(TuningAction::SetTunedNotes { id: ID, notes });
    assert_eq!(hear(sung()).unwrap().notes, sung());
    assert_eq!(
        hear(vec![note(1, 0.0, 1.0, 60.0), note(2, 0.9, 2.0, 60.0)]),
        Err(TuningError::BadNotes)
    );
    assert_eq!(
        hear(vec![note(1, 0.0, 1.0, 60.0), note(1, 1.0, 2.0, 60.0)]),
        Err(TuningError::BadNotes)
    );
    assert_eq!(hear(vec![]), Err(TuningError::BadNotes));
}

#[test]
fn a_scale_finds_its_nearest_note_and_notes_find_their_scale() {
    let a_minor = Scale::new(9, ScaleKind::Minor);
    assert_eq!([56.9, 58.4, 58.6, 61.4].map(|pitch| a_minor.nearest(pitch)), [57, 59, 59, 62]);
    assert!(
        ScaleKind::ALL
            .iter()
            .all(|kind| kind.steps()[0] == 0 && kind.steps().windows(2).all(|w| w[0] < w[1]))
    );
    let line = [57.1, 59.0, 60.0, 62.1, 64.0, 57.0, 64.0, 57.0].iter().enumerate();
    let notes: Vec<Note> = line.map(|(n, sung)| note(n as u32, n as f64, n as f64 + 0.9, *sung)).collect();
    assert_eq!(best_scale(&notes), Some(a_minor));
    assert_eq!(best_scale(&[]), None);
}

/// F sharps sung nearly a quarter tone flat would otherwise be Fs.
#[test]
fn a_note_sung_between_two_hardly_counts_for_the_scale() {
    let line = [67.0, 71.0, 74.0, 60.0, 64.0, 69.0, 66.0, 65.45, 65.45, 65.45, 67.0]
        .iter()
        .enumerate();
    let notes: Vec<Note> = line.map(|(n, sung)| note(n as u32, n as f64, n as f64 + 0.9, *sung)).collect();
    assert_eq!(best_scale(&notes), Some(Scale::new(7, ScaleKind::Major)));
}

#[test]
fn an_action_reads_from_the_little_json_an_agent_writes() {
    let action: TuningAction =
        serde_json::from_str(r#"{"action":"snap_tuned_notes","id":1,"snap":{"scale":{"root":9,"kind":"minor"},"strength":0.6}}"#).unwrap();
    let TuningAction::SnapTunedNotes { notes, snap, .. } = action else {
        panic!("{action:?}")
    };
    assert!(notes.is_empty());
    assert_eq!(
        snap,
        Snap {
            scale: Scale::new(9, ScaleKind::Minor),
            strength: 0.6,
            ..Snap::NATURAL
        }
    );
}

#[test]
fn a_scale_is_read_as_a_person_writes_it_and_as_its_said() {
    let read = |text: &str| text.parse::<Scale>();
    for (text, root, kind) in [
        ("A major", 9, ScaleKind::Major),
        ("Bb minor", 10, ScaleKind::Minor),
        ("F#m", 6, ScaleKind::Minor),
        ("c", 0, ScaleKind::Major),
        ("Cb", 11, ScaleKind::Major),
        ("D Dorian", 2, ScaleKind::Dorian),
        ("chromatic", 0, ScaleKind::Chromatic),
    ] {
        assert_eq!(read(text), Ok(Scale::new(root, kind)), "{text}");
    }
    for text in ["", "H major", "A jazz", "♭"] {
        assert_eq!(read(text), Err(NoSuchScale(text.into())));
    }
    for kind in ScaleKind::ALL {
        for root in 0..12 {
            let scale = Scale::new(root, kind);
            let same = if kind == ScaleKind::Chromatic { Scale::CHROMATIC } else { scale };
            assert_eq!(read(&scale.to_string()), Ok(same), "{scale}");
        }
    }
}

#[test]
fn a_doubtful_note_is_snapped_only_when_named_or_when_all_are() {
    let quiet = Tuning {
        notes: vec![
            note(1, 0.0, 1.0, 57.3),
            Note {
                confidence: 0.4,
                ..note(2, 1.0, 2.0, 59.7)
            },
        ],
        bypass: false,
    };
    let moved = |notes: &[u32], doubtful| {
        let snap = TuningAction::SnapTunedNotes {
            id: ID,
            notes: notes.iter().map(|id| NoteId(*id)).collect(),
            snap: Snap::NATURAL,
            doubtful,
        };
        snap.apply(&quiet)
            .unwrap()
            .notes
            .iter()
            .map(|note| !note.edit.is_none())
            .collect::<Vec<_>>()
    };
    assert_eq!(moved(&[], false), [true, false]);
    assert_eq!(moved(&[], true), [true, true]);
    assert_eq!(moved(&[2], false), [false, true]);
}

#[test]
fn a_transition_belongs_to_the_outgoing_note_and_round_trips() {
    let set = |milliseconds| {
        after(TuningAction::SetTunedTransition {
            id: ID,
            notes: vec![NoteId(1)],
            milliseconds,
        })
    };
    for ms in [0.0, 17.0, 200.0] {
        let tuning = set(ms).unwrap();
        assert_eq!(edit_of(&tuning, 1).transition_ms, ms);
        assert_eq!(edit_of(&tuning, 2).transition_ms, 40.0);
        assert_eq!(Tuning::from_data(&tuning.write_into(&item::KindData::new())), Some(tuning));
    }
    for ms in [-1.0, 201.0, f64::NAN] {
        assert!(matches!(set(ms), Err(TuningError::TransitionOutOfRange { .. })));
    }
}
