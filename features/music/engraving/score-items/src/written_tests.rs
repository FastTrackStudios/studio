use super::*;
use finale_import::score::model::NoteTypeValue as T;

/// A value splits into the note values that add to it: a dotted one only
/// on its own beat.
#[test]
fn a_length_is_written_as_note_values_that_add_up_to_it() {
    let q = TICKS_PER_QUARTER;
    let kinds = |ticks, at| values_of(ticks, at).into_iter().map(|(_, t, d)| (t, d)).collect::<Vec<_>>();
    assert_eq!(kinds(q, 0), [(T::Quarter, 0)]);
    assert_eq!(kinds(q * 3 / 2, 0), [(T::Quarter, 1)]);
    assert_eq!(
        kinds(q * 3 / 2, q / 2),
        [(T::Quarter, 0), (T::Eighth, 0)],
        "off the beat: tied, not dotted"
    );
    assert_eq!(kinds(q * 4, 0), [(T::Whole, 0)]);
    assert_eq!(kinds(q * 5, 0), [(T::Whole, 0), (T::Quarter, 0)]);
}

use crate::engrave::{Geometry, engrave_staff};
use crate::instrument::{Instrument, StaffClef};
use midi_item::{Articulation, Mark, MidiItem, MidiItemAction, Note as Played};
use tempo_map::{TempoMap, TimeSignature};

const Q: i64 = TICKS_PER_QUARTER;

fn item(notes: &[(i64, i64, u8)]) -> MidiItem {
    let mut midi = MidiItem::new();
    for (n, (start, length, pitch)) in (1..).zip(notes) {
        midi.notes.insert(NoteId(n), Played::new(*start, *length, *pitch, 100));
    }
    midi
}

/// `midi` for `bars` bars of 4/4 at 120, on a track named `track`.
fn staff_of(midi: &MidiItem, bars: usize, track: &str) -> Staff {
    let tempo = TempoMap::constant(120.0, TimeSignature::new(4, 4));
    Staff::of_item(midi, (0.0, bars as f64 * 2.0), &tempo, track)
}

fn edited(midi: &MidiItem, action: MidiItemAction) -> MidiItem {
    midi.apply(&action).expect("taken")
}

const ID: item::ItemId = item::ItemId(1);

/// Each chord of the first bar: its tick, how long, and its notes' pitches
/// with whether each is tied on.
fn chords(score: &Score) -> Vec<(u32, u32, Vec<(i32, bool)>)> {
    let events = &score.parts[0].measures[0].events;
    let chord = |event: &Event| match event {
        Event::Chord(chord) => {
            let notes = chord.notes.iter().map(|note| (note.pitch.midi(), note.tie_start)).collect();
            Some((chord.tick, chord.duration, notes))
        }
        Event::Rest(_) => None,
    };
    events.iter().filter_map(chord).collect()
}

/// A held note under two quarters: apart in the part, one rhythm on the
/// drawn staff, nothing of either lost.
#[test]
fn a_held_second_voice_is_drawn_tied_under_the_first() {
    let midi = item(&[(0, Q, 72), (Q, Q, 74), (0, 2 * Q, 60)]);
    let midi = edited(
        &midi,
        MidiItemAction::SetNotesVoice {
            id: ID,
            notes: vec![NoteId(3)].into(),
            voice: 2,
        },
    );
    let staff = staff_of(&midi, 1, "Violin");
    let q = Q as u32;
    let mut apart = chords(&score(&staff));
    apart.sort();
    assert_eq!(
        apart,
        [(0, q, vec![(72, false)]), (0, 2 * q, vec![(60, false)]), (q, q, vec![(74, false)])]
    );
    assert_eq!(
        chords(&drawn(&staff)),
        [(0, q, vec![(60, true), (72, false)]), (q, q, vec![(60, false), (74, false)])]
    );
    assert_eq!(notes_at(&staff, (0, q), 1), [NoteId(3), NoteId(2)], "the held note is there too");
}

/// Played short, written long: the length written is the notation's.
#[test]
fn a_note_is_written_as_long_as_its_notation_says() {
    let midi = item(&[(30, Q / 2, 60)]);
    let q = Q as u32;
    let as_written = edited(
        &midi,
        MidiItemAction::SetNotesWritten {
            id: ID,
            notes: vec![NoteId(1)].into(),
            length: Some(2 * Q),
            later: -30,
        },
    );
    assert_eq!(as_written.notes[&NoteId(1)], midi.notes[&NoteId(1)], "it sounds as it did");
    assert_eq!(chords(&score(&staff_of(&as_written, 1, "Violin"))), [(0, 2 * q, vec![(60, false)])]);
}

/// What's drawn on a line or space, and what's written there: each other's
/// inverse, through the key and a transposing part.
#[test]
fn a_place_on_the_staff_is_the_pitch_drawn_there() {
    let mut midi = item(&[(0, Q, 66)]);
    let key = midi_item::Event {
        at: 0,
        body: midi_item::Body::Key { sharps: 2, minor: false },
    };
    midi.events.insert(midi_item::EventId(1), key);
    for track in ["Violin", "Clarinet", "Cello", "Horn"] {
        let staff = staff_of(&midi, 1, track);
        for pitch in [62, 64, 66, 67, 69, 71, 73, 74] {
            let note = StaffNote {
                pitch,
                ..staff.notes[0].clone()
            };
            assert_eq!(pitch_at(&staff, height(&staff, &note), 0), Some(pitch), "{track} {pitch}");
        }
    }
    let bottom = StaffClef::Treble.bottom_line();
    let plain = staff_of(&item(&[]), 1, "Violin");
    assert_eq!(pitch_at(&plain, bottom, 0), Some(64), "a treble staff's bottom line is E");
    assert_eq!(pitch_at(&plain, StaffClef::Bass.bottom_line(), 0), Some(43));
    assert_eq!(pitch_at(&plain, 200, 0), None);
}

/// A notehead knows its note, and is drawn at the place that note is.
#[test]
fn each_notehead_is_its_note() {
    for (track, notes) in [
        ("Violin", vec![(0, Q, 64), (0, Q, 67), (Q, 2 * Q, 77)]),
        ("Piano", vec![(0, Q, 43), (0, Q, 76), (2 * Q, Q, 72)]),
    ] {
        let staff = staff_of(&item(&notes), 1, track);
        let geometry = Geometry {
            widths: vec![400.0],
            height: 200.0,
            spatium: 6.0,
            staves: staff.instrument.staves(),
            chart: false,
        };
        let engraved = engrave_staff(&staff, &geometry, None).expect("engraved");
        let mut seen = Vec::new();
        for head in &engraved.heads {
            for (note, at) in head.notes.iter().zip(&head.boxes) {
                let own = staff.notes.iter().find(|own| own.id == *note).expect("the item's");
                let (on, place) = geometry.position_at(at.center().y);
                let clef = staff.instrument.clefs[usize::from(on) - 1].expect("a staff");
                assert_eq!(on, head.staff, "{track}");
                assert_eq!(clef.bottom_line() + place, height(&staff, own), "{track} {note:?}");
                seen.push(*note);
            }
        }
        seen.sort();
        assert_eq!(seen, [NoteId(1), NoteId(2), NoteId(3)], "{track}");
    }
}

/// Written out and read back by the importer: the same part.
#[test]
fn a_part_written_as_musicxml_reads_back_the_same() {
    let midi = item(&[(0, Q, 61), (0, Q, 65), (Q, Q / 2, 66), (3 * Q, 2 * Q, 60), (0, 3 * Q, 49)]);
    let voice = MidiItemAction::SetNotesVoice {
        id: ID,
        notes: vec![NoteId(5)].into(),
        voice: 2,
    };
    let mark = MidiItemAction::MarkNotes {
        id: ID,
        notes: vec![NoteId(3)].into(),
        mark: Mark::Articulation(Articulation::Staccato),
        on: Some(true),
    };
    let midi = edited(&edited(&midi, voice), mark);
    for track in ["Violin & \"Viola\"", "Clarinet", "Piano"] {
        let staff = staff_of(&midi, 2, track);
        let text = crate::musicxml(&staff);
        let read = finale_import::score::import::import_bytes(text.clone().into_bytes()).unwrap_or_else(|why| panic!("{why}\n{text}"));
        let written = score(&staff);
        let events = |score: &Score| -> Vec<Vec<String>> {
            let measures = score.parts[0].measures.iter();
            let told = |event: &Event| match event {
                Event::Chord(chord) => {
                    let mut notes: Vec<_> = chord
                        .notes
                        .iter()
                        .map(|note| (note.pitch.midi(), note.tie_start, note.tie_stop))
                        .collect();
                    notes.sort_unstable();
                    let marks = &chord.articulations;
                    Some(format!(
                        "{} {} {} {:?} {notes:?} {marks:?}",
                        chord.staff, chord.tick, chord.duration, chord.written
                    ))
                }
                Event::Rest(_) => None,
            };
            let sorted = |measure: &Measure| {
                let mut told: Vec<String> = measure.events.iter().filter_map(told).collect();
                told.sort();
                told
            };
            measures.map(sorted).collect()
        };
        assert_eq!(events(&read), events(&written), "{text}");
        assert_eq!(read.parts[0].name, track);
    }
    assert!(crate::musicxml(&staff_of(&midi, 2, "Clarinet")).contains("<chromatic>-2</chromatic>"));
    assert_eq!(Instrument::for_track("Clarinet", &[]).written.semitones, 2);
}
