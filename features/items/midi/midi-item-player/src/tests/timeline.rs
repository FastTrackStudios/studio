//! A track's MIDI as the timeline a hosted plug-in reads: quarter notes
//! through the tempo map, items cut and muted as they play, the tempo map's
//! points with their meters.

use crate::timeline;
use item::{Item, ItemId, Song};
use midi_item::{MidiItem, Note, NoteId};
use tempo_map::{TempoMap, TempoPoint, TempoShape, TimeSignature};
use timebase::Timebases;
use track::TrackId;

/// A quarter note, in ticks.
const Q: i64 = 960;

fn midi(position: f64, length: f64, notes: &[(i64, i64, u8)]) -> Item {
    let mut content = MidiItem::new();
    for (n, (start, ticks, pitch)) in notes.iter().enumerate() {
        content.notes.insert(NoteId(n as u64), Note::new(*start, *ticks, *pitch, 100));
    }
    content.item(ItemId(1), TrackId(1), position, length)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-5
}

#[test]
fn notes_are_in_quarter_notes_through_the_tempo_map_however_it_changes() {
    // 120 bpm, then 60 from 1 s (quarter 2), ramping back from 2 s in 3/4.
    let mut ramp = TempoPoint::new(2.0, 60.0);
    ramp.shape = TempoShape::Linear;
    ramp.signature = Some(TimeSignature::new(3, 4));
    let tempo = TempoMap::from_points(120.0, TimeSignature::COMMON, [TempoPoint::new(1.0, 60.0), ramp]);
    let notes: Vec<(i64, i64, u8)> = (0..4).map(|beat| (beat * Q, Q / 2, 60 + beat as u8)).collect();
    let item = midi(0.0, 4.0, &notes);
    let timebases = Timebases::default();
    let read = timeline(&[&item], &Song::new(&tempo, &timebases)).expect("notes");
    let starts: Vec<f64> = read.notes.iter().map(|note| note.start_qn).collect();
    for (got, want) in starts.iter().zip([0.0, 1.0, 2.0, 3.0]) {
        assert!(close(*got, want), "{starts:?}");
    }
    assert!(close(read.notes[2].end_qn, 2.5), "half a beat long at 60 too");
    assert_eq!(
        (read.notes[0].key, read.notes[0].velocity, read.notes[0].release_velocity),
        (60, 100, 64)
    );
    assert_eq!(read.tempo.len(), 3);
    assert!(close(read.tempo[1].qn, 2.0) && read.tempo[1].bpm == 60.0 && !read.tempo[1].ramp);
    assert!(read.tempo[2].ramp && (read.tempo[2].numerator, read.tempo[2].denominator) == (3, 4));
    assert!(read.end_qn > 3.0);
}

#[test]
fn a_muted_item_or_one_with_nothing_in_it_is_no_timeline() {
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    let timebases = Timebases::default();
    let song = Song::new(&tempo, &timebases);
    let mut muted = midi(0.0, 2.0, &[(0, Q, 60)]);
    muted.muted = true;
    assert_eq!(timeline(&[&muted], &song), None);
    assert_eq!(timeline(&[&midi(0.0, 2.0, &[])], &song), None);
    let cut = midi(0.0, 0.25, &[(0, 4 * Q, 60)]);
    let read = timeline(&[&cut], &song).unwrap();
    assert!(close(read.notes[0].end_qn, 0.5), "cut at its item's end");
}

/// Each note has an id that survives an edit of the note, a looped
/// item's laps have their own, a note's articulation (its notation) is
/// named once in the timeline's table, and its expressions point at it.
#[test]
fn notes_keep_their_ids_articulations_and_expressions() {
    use midi_item::{Body, Dimension, Event, EventId, Notation, NotationKind};
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    let timebases = Timebases::default();
    let song = Song::new(&tempo, &timebases);
    let build = |pitch: u8, looped: bool| {
        let mut content = MidiItem::new();
        content.length = 2 * Q;
        content.notes.insert(NoteId(5), Note::new(0, Q, pitch, 100));
        content.notes.insert(NoteId(6), Note::new(Q, Q, 64, 100));
        content
            .notation
            .insert(NoteId(6), vec![Notation::new(NotationKind::Articulation, "staccato")]);
        content.events.insert(
            EventId(1),
            Event {
                at: Q / 2,
                body: Body::Expression {
                    note: NoteId(5),
                    dimension: Dimension::Tuning,
                    value: -0.5,
                },
            },
        );
        let mut item = content.item(ItemId(9), TrackId(1), 0.0, if looped { 2.0 } else { 1.0 });
        item.loop_source = looped;
        item
    };
    let read = timeline(&[&build(60, false)], &song).expect("notes");
    let edited = timeline(&[&build(62, false)], &song).expect("notes");
    assert_eq!(
        read.notes[0].id, edited.notes[0].id,
        "the same note, its pitch edited, keeps its id"
    );
    assert_ne!(read.notes[0].id, read.notes[1].id);
    assert_eq!(read.articulations, ["staccato"]);
    assert_eq!((read.notes[0].articulation, read.notes[1].articulation), (None, Some(0)));
    assert_eq!(read.expressions.len(), 1);
    let expression = read.expressions[0];
    assert_eq!(
        (expression.note, expression.kind, expression.value),
        (0, plugin_host::ExpressionKind::Tuning, -0.5)
    );
    assert!(close(expression.qn, 0.5));

    let looped = timeline(&[&build(60, true)], &song).expect("notes");
    assert_eq!(looped.notes.len(), 4, "two laps");
    assert_ne!(looped.notes[0].id, looped.notes[2].id, "each lap its own id");
    assert_eq!(
        looped.notes[3].articulation,
        Some(0),
        "the second lap's note keeps its articulation"
    );
    assert_eq!(looped.expressions.len(), 2, "each lap's expression");
}
