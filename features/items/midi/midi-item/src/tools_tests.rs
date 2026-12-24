//! The editing tools (#835): each action does what it says and is refused
//! as it says, with plain values; the invariants that are cheap, as
//! property tests.

extern crate std;

use std::{vec, vec::Vec};

use proptest::prelude::*;
use spelling::{Letter, Spelling};

use super::tools::{Axis, Direction, Grid, Groove, GrooveStep, QuantizeWhat, Scale, StrumShape, Toward};
use super::*;

const ID: ItemId = ItemId(1);
const Q: i64 = TICKS_PER_QUARTER;

fn n(id: u64) -> NoteId {
    NoteId(id)
}

/// Notes `(start, length, pitch, velocity)`, ids 1 up.
fn with(notes: &[(i64, i64, u8, u8)]) -> MidiItem {
    let mut content = MidiItem::new();
    for (i, (start, length, pitch, velocity)) in notes.iter().enumerate() {
        content.notes.insert(n(i as u64 + 1), Note::new(*start, *length, *pitch, *velocity));
    }
    content
}

fn ids(content: &MidiItem) -> Vec<NoteId> {
    content.notes.keys().copied().collect()
}

fn note(content: &MidiItem, id: u64) -> Note {
    content.notes[&n(id)]
}

fn pitches(content: &MidiItem) -> Vec<u8> {
    content.notes.values().map(|note| note.pitch).collect()
}

fn starts(content: &MidiItem) -> Vec<i64> {
    content.notes.values().map(|note| note.start).collect()
}

fn c_major() -> Scale {
    Scale::major(Spelling::new(Letter::C, 0))
}

fn quantize(notes: Vec<NoteId>, grid: Grid, strength: f64) -> MidiItemAction {
    MidiItemAction::QuantizeTo {
        id: ID,
        notes: notes.into(),
        grid,
        strength,
        what: QuantizeWhat::default(),
        within: 0,
        leave: 0,
    }
}

// ── quantise ───────────────────────────────────────────────────────────

#[test]
fn quantize_to_a_straight_grid_at_full_strength_lands_on_it_and_keeps_ends() {
    let c = with(&[(10, 470, 60, 100), (500, 200, 62, 100)]);
    let after = c.apply(&quantize(ids(&c), Grid::straight(240), 1.0)).unwrap();
    assert_eq!(starts(&after), vec![0, 480]);
    assert_eq!(note(&after, 1).end(), 480, "the end stays where it was");
}

#[test]
fn swing_moves_every_second_point_late_by_a_third_of_a_division_at_full() {
    let grid = Grid {
        division: 480,
        offset: 0,
        swing: 1.0,
    };
    assert_eq!(grid.nearest(470), (480 + 160, 1), "the off-beat is late");
    assert_eq!(grid.nearest(950), (960, 2), "the beat isn't");
    let half = Grid { swing: 0.5, ..grid };
    assert_eq!(half.nearest(560).0, 560, "half swing: 80 late");
}

#[test]
fn quantize_to_with_a_range_moves_only_notes_near_enough_and_leaves_the_close_ones() {
    let c = with(&[(5, 100, 60, 100), (60, 100, 62, 100), (200, 100, 64, 100)]);
    let action = MidiItemAction::QuantizeTo {
        id: ID,
        notes: ids(&c).into(),
        grid: Grid::straight(240),
        strength: 1.0,
        what: QuantizeWhat::default(),
        within: 70,
        leave: 10,
    };
    let after = c.apply(&action).unwrap();
    assert_eq!(
        starts(&after),
        vec![5, 0, 240],
        "5 is left (within 10), 60 moves (within 70), 200 moves"
    );
}

#[test]
fn quantize_to_ends_and_lengths() {
    let c = with(&[(0, 500, 60, 100)]);
    let ends = MidiItemAction::QuantizeTo {
        id: ID,
        notes: ids(&c).into(),
        grid: Grid::straight(240),
        strength: 1.0,
        what: QuantizeWhat {
            starts: true,
            ends: true,
            lengths: false,
        },
        within: 0,
        leave: 0,
    };
    assert_eq!(note(&c.apply(&ends).unwrap(), 1).length, 480);
    let lengths = MidiItemAction::QuantizeTo {
        id: ID,
        notes: ids(&c).into(),
        grid: Grid::straight(240),
        strength: 1.0,
        what: QuantizeWhat {
            starts: false,
            ends: false,
            lengths: true,
        },
        within: 0,
        leave: 0,
    };
    assert_eq!(note(&c.apply(&lengths).unwrap(), 1).length, 480);
}

#[test]
fn quantize_to_is_refused_a_bad_grid_strength_or_both_ends_and_lengths() {
    let c = with(&[(0, 500, 60, 100)]);
    assert_eq!(c.apply(&quantize(ids(&c), Grid::straight(0), 1.0)), Err(MidiItemError::BadAmount));
    assert_eq!(
        c.apply(&quantize(
            ids(&c),
            Grid {
                swing: 2.0,
                ..Grid::straight(240)
            },
            1.0
        )),
        Err(MidiItemError::BadAmount)
    );
    assert_eq!(c.apply(&quantize(ids(&c), Grid::straight(240), 1.5)), Err(MidiItemError::BadAmount));
    let both = MidiItemAction::QuantizeTo {
        id: ID,
        notes: ids(&c).into(),
        grid: Grid::straight(240),
        strength: 1.0,
        what: QuantizeWhat {
            starts: true,
            ends: true,
            lengths: true,
        },
        within: 0,
        leave: 0,
    };
    assert_eq!(c.apply(&both), Err(MidiItemError::BadAmount));
    assert_eq!(
        c.apply(&quantize(vec![n(9)], Grid::straight(240), 1.0)),
        Err(MidiItemError::NoSuchNote { note: n(9) })
    );
}

fn groove() -> Groove {
    // A bar of eighths: every off-beat 60 late, at 0.5 velocity, half as long.
    let steps = (0..8)
        .map(|k| {
            if k % 2 == 1 {
                GrooveStep {
                    at: k * 480 + 60,
                    velocity: 0.5,
                    length: 0.5,
                }
            } else {
                GrooveStep {
                    at: k * 480,
                    velocity: 1.0,
                    length: 1.0,
                }
            }
        })
        .collect();
    Groove {
        name: "late eighths".into(),
        length: 4 * Q,
        steps,
    }
}

#[test]
fn quantize_to_groove_at_half_strength_moves_halfway() {
    let c = with(&[(480, 400, 60, 100)]);
    let action = MidiItemAction::QuantizeToGroove {
        id: ID,
        notes: ids(&c).into(),
        groove: groove(),
        timing: 0.5,
        velocity: 1.0,
        length: 1.0,
    };
    let after = note(&c.apply(&action).unwrap(), 1);
    assert_eq!((after.start, after.velocity, after.length), (510, 50, 200));
}

#[test]
fn quantize_to_groove_is_refused_an_empty_or_bad_groove() {
    let c = with(&[(480, 400, 60, 100)]);
    let empty = Groove {
        name: "none".into(),
        length: 3840,
        steps: vec![],
    };
    assert_eq!(
        c.apply(&MidiItemAction::QuantizeToGroove {
            id: ID,
            notes: ids(&c).into(),
            groove: empty,
            timing: 1.0,
            velocity: 0.0,
            length: 0.0
        }),
        Err(MidiItemError::EmptyGroove)
    );
    let outside = Groove {
        name: "past".into(),
        length: 480,
        steps: vec![GrooveStep {
            at: 500,
            velocity: 1.0,
            length: 1.0,
        }],
    };
    assert_eq!(
        c.apply(&MidiItemAction::QuantizeToGroove {
            id: ID,
            notes: ids(&c).into(),
            groove: outside,
            timing: 1.0,
            velocity: 0.0,
            length: 0.0
        }),
        Err(MidiItemError::BadAmount)
    );
    assert_eq!(
        c.apply(&MidiItemAction::QuantizeToGroove {
            id: ID,
            notes: ids(&c).into(),
            groove: groove(),
            timing: -1.0,
            velocity: 0.0,
            length: 0.0
        }),
        Err(MidiItemError::BadAmount)
    );
}

#[test]
fn a_groove_extracted_from_notes_played_to_it_is_that_groove() {
    let played: Vec<(i64, i64, u8)> = (0..16)
        .map(|k| if k % 2 == 1 { (k * 480 + 60, 200, 50) } else { (k * 480, 400, 100) })
        .collect();
    let learnt = Groove::extract("learnt", &played, 4 * Q, 480);
    assert_eq!(learnt.steps.len(), 8);
    assert_eq!(learnt.steps[1].at, 540, "the off-beat's lateness");
    assert_eq!(learnt.steps[0].at, 0);
    assert!(learnt.steps[1].velocity < learnt.steps[0].velocity, "off-beats quieter");
}

// ── length and time ────────────────────────────────────────────────────

#[test]
fn stretch_notes_doubles_about_the_anchor_and_is_refused_a_bad_factor() {
    let c = with(&[(960, 480, 60, 100), (1920, 480, 62, 100)]);
    let after = c
        .apply(&MidiItemAction::StretchNotes {
            id: ID,
            notes: ids(&c).into(),
            anchor: 960,
            factor: 2.0,
        })
        .unwrap();
    assert_eq!((note(&after, 1).start, note(&after, 1).length), (960, 960));
    assert_eq!((note(&after, 2).start, note(&after, 2).length), (2880, 960));
    assert_eq!(
        c.apply(&MidiItemAction::StretchNotes {
            id: ID,
            notes: ids(&c).into(),
            anchor: 0,
            factor: 0.0
        }),
        Err(MidiItemError::BadAmount)
    );
    assert_eq!(
        c.apply(&MidiItemAction::StretchNotes {
            id: ID,
            notes: ids(&c).into(),
            anchor: 5000,
            factor: 3.0
        }),
        Err(MidiItemError::BeforeTheContent)
    );
}

#[test]
fn set_scale_and_fix_note_lengths() {
    let c = with(&[(0, 500, 60, 100)]);
    assert_eq!(
        note(
            &c.apply(&MidiItemAction::SetNoteLength {
                id: ID,
                notes: ids(&c).into(),
                length: 240
            })
            .unwrap(),
            1
        )
        .length,
        240
    );
    assert_eq!(
        c.apply(&MidiItemAction::SetNoteLength {
            id: ID,
            notes: ids(&c).into(),
            length: 0
        }),
        Err(MidiItemError::TooShort)
    );
    assert_eq!(
        note(
            &c.apply(&MidiItemAction::ScaleNoteLength {
                id: ID,
                notes: ids(&c).into(),
                factor: 0.5
            })
            .unwrap(),
            1
        )
        .length,
        250
    );
    assert_eq!(
        c.apply(&MidiItemAction::ScaleNoteLength {
            id: ID,
            notes: ids(&c).into(),
            factor: -1.0
        }),
        Err(MidiItemError::BadAmount)
    );
    assert_eq!(
        note(
            &c.apply(&MidiItemAction::FixLengthsToGrid {
                id: ID,
                notes: ids(&c).into(),
                grid: 240
            })
            .unwrap(),
            1
        )
        .length,
        480
    );
    assert_eq!(
        c.apply(&MidiItemAction::FixLengthsToGrid {
            id: ID,
            notes: ids(&c).into(),
            grid: 0
        }),
        Err(MidiItemError::BadAmount)
    );
}

#[test]
fn trim_overlaps_ends_a_note_where_the_next_on_its_pitch_starts() {
    let c = with(&[(0, 900, 60, 100), (480, 480, 60, 100), (0, 900, 64, 100)]);
    let after = c
        .apply(&MidiItemAction::TrimOverlaps {
            id: ID,
            notes: ids(&c).into(),
        })
        .unwrap();
    assert_eq!(note(&after, 1).length, 480, "cut at the next C");
    assert_eq!(note(&after, 3).length, 900, "E overlaps nothing on its pitch");
}

// ── strum ──────────────────────────────────────────────────────────────

fn chord() -> MidiItem {
    with(&[
        (0, 960, 60, 100),
        (0, 960, 64, 100),
        (0, 960, 67, 100),
        (960, 960, 60, 100),
        (960, 960, 64, 100),
        (960, 960, 67, 100),
    ])
}

#[test]
fn strum_spreads_a_chord_upwards_by_its_spread() {
    let c = chord();
    let shape = StrumShape {
        spread: 60,
        direction: Direction::Up,
        curve: 1.0,
        velocity_tilt: -20,
        jitter: 0,
    };
    let after = c
        .apply(&MidiItemAction::StrumChords {
            id: ID,
            notes: vec![n(1), n(2), n(3)].into(),
            shape,
            seed: 0,
        })
        .unwrap();
    assert_eq!(
        [note(&after, 1).start, note(&after, 2).start, note(&after, 3).start],
        [0, 30, 60],
        "low to high"
    );
    assert_eq!(note(&after, 3).end(), 960, "ends kept");
    assert_eq!([note(&after, 1).velocity, note(&after, 3).velocity], [100, 80], "tilted");
}

#[test]
fn strum_alternates_chord_by_chord_and_one_seed_gives_one_result() {
    let c = chord();
    let shape = StrumShape {
        spread: 60,
        direction: Direction::Alternate,
        curve: 1.0,
        velocity_tilt: 0,
        jitter: 0,
    };
    let after = c
        .apply(&MidiItemAction::StrumChords {
            id: ID,
            notes: ids(&c).into(),
            shape,
            seed: 0,
        })
        .unwrap();
    assert_eq!(note(&after, 1).start, 0, "the first chord up: its low note first");
    assert_eq!(note(&after, 6).start, 960, "the second down: its high note first");
    assert_eq!(note(&after, 4).start, 1020);
    let jitter = StrumShape { jitter: 20, ..shape };
    let once = c
        .apply(&MidiItemAction::StrumChords {
            id: ID,
            notes: ids(&c).into(),
            shape: jitter,
            seed: 7,
        })
        .unwrap();
    assert_eq!(
        once,
        c.apply(&MidiItemAction::StrumChords {
            id: ID,
            notes: ids(&c).into(),
            shape: jitter,
            seed: 7
        })
        .unwrap()
    );
    let bad = StrumShape { spread: -1, ..shape };
    assert_eq!(
        c.apply(&MidiItemAction::StrumChords {
            id: ID,
            notes: ids(&c).into(),
            shape: bad,
            seed: 0
        }),
        Err(MidiItemError::BadAmount)
    );
}

// ── pitch ──────────────────────────────────────────────────────────────

#[test]
fn invert_about_a_pitch_twice_is_the_identity() {
    let c = with(&[(0, 480, 60, 100), (480, 480, 64, 100), (960, 480, 67, 100)]);
    let invert = MidiItemAction::InvertNotes {
        id: ID,
        notes: ids(&c).into(),
        axis: Axis::Pitch { pitch: 62 },
    };
    let once = c.apply(&invert).unwrap();
    assert_eq!(pitches(&once), vec![64, 60, 57]);
    assert_eq!(once.apply(&invert).unwrap(), c);
}

#[test]
fn invert_in_a_scale_mirrors_degrees_and_respells_spelt_notes() {
    let mut c = with(&[(0, 480, 64, 100), (480, 480, 65, 100)]);
    c.notes.get_mut(&n(1)).unwrap().spelling = Some(Spelling::new(Letter::E, 0));
    let invert = MidiItemAction::InvertNotes {
        id: ID,
        notes: ids(&c).into(),
        axis: Axis::Degree {
            scale: c_major(),
            pitch: 62,
        },
    };
    let once = c.apply(&invert).unwrap();
    assert_eq!(pitches(&once), vec![60, 59], "E about D is C, F is B (diatonic)");
    assert_eq!(note(&once, 1).spelling, Some(Spelling::new(Letter::C, 0)));
    assert_eq!(once.apply(&invert).unwrap(), c);
    let off = MidiItemAction::InvertNotes {
        id: ID,
        notes: ids(&c).into(),
        axis: Axis::Degree {
            scale: c_major(),
            pitch: 61,
        },
    };
    assert_eq!(c.apply(&off), Err(MidiItemError::OffScale { pitch: 61 }));
}

#[test]
fn a_pitch_leaving_the_range_refuses_the_whole_edit() {
    let c = with(&[(0, 480, 60, 100), (480, 480, 120, 100)]);
    let invert = MidiItemAction::InvertNotes {
        id: ID,
        notes: ids(&c).into(),
        axis: Axis::Pitch { pitch: 10 },
    };
    assert_eq!(
        c.apply(&invert),
        Err(MidiItemError::PitchOutOfRange),
        "60 about 10 is -40: no note moves"
    );
    let up = MidiItemAction::TransposeInKey {
        id: ID,
        notes: ids(&c).into(),
        scale: c_major(),
        steps: 7,
    };
    assert_eq!(c.apply(&up), Err(MidiItemError::PitchOutOfRange), "120 up an octave is past 127");
}

#[test]
fn reverse_pitches_keeps_the_rhythm() {
    let c = with(&[(0, 480, 60, 100), (480, 240, 64, 100), (960, 480, 67, 100)]);
    let after = c
        .apply(&MidiItemAction::ReversePitches {
            id: ID,
            notes: ids(&c).into(),
        })
        .unwrap();
    assert_eq!(pitches(&after), vec![67, 64, 60]);
    assert_eq!(starts(&after), starts(&c));
}

#[test]
fn retrograde_twice_is_the_identity() {
    let c = with(&[(0, 480, 60, 100), (480, 240, 64, 100), (960, 960, 67, 100)]);
    let action = MidiItemAction::RetrogradeNotes {
        id: ID,
        notes: ids(&c).into(),
    };
    let once = c.apply(&action).unwrap();
    assert_eq!(starts(&once), vec![1440, 1200, 0], "the last note first");
    assert_eq!(once.apply(&action).unwrap(), c);
}

#[test]
fn transpose_in_key_keeps_every_note_in_the_scale_and_respells() {
    let mut c = with(&[(0, 480, 60, 100), (480, 480, 64, 100), (960, 480, 71, 100), (1440, 480, 61, 100)]);
    c.notes.get_mut(&n(3)).unwrap().spelling = Some(Spelling::new(Letter::B, 0));
    let after = c
        .apply(&MidiItemAction::TransposeInKey {
            id: ID,
            notes: ids(&c).into(),
            scale: c_major(),
            steps: 2,
        })
        .unwrap();
    assert_eq!(
        pitches(&after),
        vec![64, 67, 74, 65],
        "C→E, E→G, B→D; C# keeps its semitone above C: F"
    );
    assert!(after.notes.values().take(3).all(|note| c_major().contains(i32::from(note.pitch))));
    assert_eq!(
        note(&after, 3).spelling,
        Some(Spelling::new(Letter::D, 0)),
        "a spelt B, two letters up, is D"
    );
    assert_eq!(note(&after, 1).spelling, None, "a note the rule spells is still the rule's");
    let empty = Scale {
        root: Spelling::new(Letter::C, 0),
        steps: vec![],
    };
    assert_eq!(
        c.apply(&MidiItemAction::TransposeInKey {
            id: ID,
            notes: ids(&c).into(),
            scale: empty,
            steps: 1
        }),
        Err(MidiItemError::EmptyScale)
    );
    let crooked = Scale {
        root: Spelling::new(Letter::C, 0),
        steps: vec![0, 4, 2],
    };
    assert_eq!(
        c.apply(&MidiItemAction::TransposeInKey {
            id: ID,
            notes: ids(&c).into(),
            scale: crooked,
            steps: 1
        }),
        Err(MidiItemError::BadAmount)
    );
}

#[test]
fn snap_to_scale_up_down_and_nearest() {
    let c = with(&[(0, 480, 61, 100), (480, 480, 63, 100)]);
    let snap = |toward| {
        c.apply(&MidiItemAction::SnapToScale {
            id: ID,
            notes: ids(&c).into(),
            scale: c_major(),
            toward,
        })
        .unwrap()
    };
    assert_eq!(pitches(&snap(Toward::Up)), vec![62, 64]);
    assert_eq!(pitches(&snap(Toward::Down)), vec![60, 62]);
    assert_eq!(pitches(&snap(Toward::Nearest)), vec![60, 62], "a tie goes down");
}

#[test]
fn add_chord_tones_stacks_a_triad_in_the_scale() {
    let c = with(&[(0, 480, 62, 90)]);
    let after = c
        .apply(&MidiItemAction::AddChordTones {
            id: ID,
            notes: ids(&c).into(),
            scale: c_major(),
            degrees: vec![2, 4],
            first: n(100),
        })
        .unwrap();
    assert_eq!(pitches(&after), vec![62, 65, 69], "D minor: D F A");
    assert_eq!(note(&after, 100).velocity, 90);
    assert_eq!(
        c.apply(&MidiItemAction::AddChordTones {
            id: ID,
            notes: ids(&c).into(),
            scale: c_major(),
            degrees: vec![2],
            first: n(1)
        }),
        Err(MidiItemError::NoteExists { note: n(1) })
    );
    let off = with(&[(0, 480, 61, 90)]);
    assert_eq!(
        off.apply(&MidiItemAction::AddChordTones {
            id: ID,
            notes: ids(&off).into(),
            scale: c_major(),
            degrees: vec![2],
            first: n(100)
        }),
        Err(MidiItemError::OffScale { pitch: 61 })
    );
}

#[test]
fn invert_chords_and_spread_voicing() {
    let c = with(&[(0, 480, 60, 100), (0, 480, 64, 100), (0, 480, 67, 100), (0, 480, 71, 100)]);
    let up = c
        .apply(&MidiItemAction::InvertChords {
            id: ID,
            notes: ids(&c).into(),
            up: true,
        })
        .unwrap();
    assert_eq!(pitches(&up), vec![72, 64, 67, 71]);
    let down = c
        .apply(&MidiItemAction::InvertChords {
            id: ID,
            notes: ids(&c).into(),
            up: false,
        })
        .unwrap();
    assert_eq!(pitches(&down), vec![60, 64, 67, 59]);
    let drop2 = c
        .apply(&MidiItemAction::SpreadVoicing {
            id: ID,
            notes: ids(&c).into(),
            drop: 2,
        })
        .unwrap();
    assert_eq!(pitches(&drop2), vec![60, 64, 55, 71], "the second highest, G, an octave down");
    assert_eq!(
        c.apply(&MidiItemAction::SpreadVoicing {
            id: ID,
            notes: ids(&c).into(),
            drop: 0
        }),
        Err(MidiItemError::BadAmount)
    );
}

// ── velocity ───────────────────────────────────────────────────────────

#[test]
fn limit_velocity_and_its_refusals() {
    let c = with(&[(0, 480, 60, 10), (480, 480, 62, 120)]);
    let after = c
        .apply(&MidiItemAction::LimitVelocity {
            id: ID,
            notes: ids(&c).into(),
            low: 40,
            high: 100,
        })
        .unwrap();
    assert_eq!(after.notes.values().map(|n| n.velocity).collect::<Vec<_>>(), vec![40, 100]);
    assert_eq!(
        c.apply(&MidiItemAction::LimitVelocity {
            id: ID,
            notes: ids(&c).into(),
            low: 100,
            high: 40
        }),
        Err(MidiItemError::BadAmount)
    );
    assert_eq!(
        c.apply(&MidiItemAction::LimitVelocity {
            id: ID,
            notes: ids(&c).into(),
            low: 0,
            high: 40
        }),
        Err(MidiItemError::VelocityOutOfRange)
    );
}

#[test]
fn curve_velocity_follows_its_shape() {
    let c = with(&[(0, 480, 60, 100), (480, 480, 62, 100), (960, 480, 64, 100)]);
    let curve = |shape| {
        c.apply(&MidiItemAction::CurveVelocity {
            id: ID,
            notes: ids(&c).into(),
            from: 20,
            to: 120,
            shape,
        })
        .unwrap()
        .notes
        .values()
        .map(|n| n.velocity)
        .collect::<Vec<_>>()
    };
    assert_eq!(curve(CurveShape::Linear), vec![20, 70, 120]);
    assert_eq!(curve(CurveShape::FastStart), vec![20, 95, 120]);
    assert_eq!(curve(CurveShape::FastEnd), vec![20, 45, 120]);
    assert_eq!(
        c.apply(&MidiItemAction::CurveVelocity {
            id: ID,
            notes: ids(&c).into(),
            from: 0,
            to: 120,
            shape: CurveShape::Linear
        }),
        Err(MidiItemError::VelocityOutOfRange)
    );
}

#[test]
fn accent_grid_raises_every_nth_point() {
    let c = with(&[
        (0, 240, 42, 80),
        (240, 240, 42, 80),
        (480, 240, 42, 80),
        (960, 240, 42, 80),
        (970, 240, 44, 80),
    ]);
    let after = c
        .apply(&MidiItemAction::AccentGrid {
            id: ID,
            notes: ids(&c).into(),
            grid: Grid::straight(240),
            every: 4,
            amount: 30,
        })
        .unwrap();
    assert_eq!(
        after.notes.values().map(|n| n.velocity).collect::<Vec<_>>(),
        vec![110, 80, 80, 110, 80],
        "points 0 and 4; off the grid, none"
    );
    assert_eq!(
        c.apply(&MidiItemAction::AccentGrid {
            id: ID,
            notes: ids(&c).into(),
            grid: Grid::straight(240),
            every: 0,
            amount: 30
        }),
        Err(MidiItemError::BadAmount)
    );
}

// ── split, glue, duplicates ────────────────────────────────────────────

#[test]
fn split_notes_at_ticks_and_at_the_grid() {
    let c = with(&[(0, 960, 60, 100)]);
    let after = c
        .apply(&MidiItemAction::SplitNotesAt {
            id: ID,
            notes: ids(&c).into(),
            at: vec![480, 0, 2000],
            first: n(10),
        })
        .unwrap();
    assert_eq!(starts(&after), vec![0, 480]);
    assert_eq!(note(&after, 10).length, 480);
    let grid = c
        .apply(&MidiItemAction::SplitNotesAtGrid {
            id: ID,
            notes: ids(&c).into(),
            grid: Grid::straight(240),
            first: n(10),
        })
        .unwrap();
    assert_eq!(starts(&grid), vec![0, 240, 480, 720]);
    assert_eq!(
        c.apply(&MidiItemAction::SplitNotesAt {
            id: ID,
            notes: ids(&c).into(),
            at: vec![480],
            first: n(1)
        }),
        Err(MidiItemError::NoteExists { note: n(1) })
    );
}

#[test]
fn glue_joins_neighbours_within_the_gap_keeping_notation() {
    let mut c = with(&[(0, 400, 60, 100), (480, 480, 60, 100), (2000, 100, 60, 100), (480, 480, 62, 100)]);
    c.notation.insert(n(2), vec![Notation::new(NotationKind::Articulation, "accent")]);
    let after = c
        .apply(&MidiItemAction::GlueNotes {
            id: ID,
            notes: ids(&c).into(),
            max_gap: 100,
        })
        .unwrap();
    assert_eq!(note(&after, 1).end(), 960);
    assert!(!after.notes.contains_key(&n(2)));
    assert!(after.notes.contains_key(&n(3)), "too far to glue");
    assert!(after.notes.contains_key(&n(4)), "another pitch");
    assert_eq!(after.notation[&n(1)].len(), 1, "the glued note's notation goes on with the first");
    assert_eq!(
        c.apply(&MidiItemAction::GlueNotes {
            id: ID,
            notes: ids(&c).into(),
            max_gap: -1
        }),
        Err(MidiItemError::BadAmount)
    );
}

#[test]
fn remove_duplicate_notes_keeps_the_first_of_each_flam() {
    let c = with(&[(0, 240, 38, 100), (8, 240, 38, 90), (480, 240, 38, 100), (0, 240, 36, 100)]);
    let after = c
        .apply(&MidiItemAction::RemoveDuplicateNotes {
            id: ID,
            notes: ids(&c).into(),
            tolerance: 10,
        })
        .unwrap();
    assert_eq!(ids(&after), vec![n(1), n(3), n(4)]);
    assert_eq!(
        c.apply(&MidiItemAction::RemoveDuplicateNotes {
            id: ID,
            notes: ids(&c).into(),
            tolerance: -1
        }),
        Err(MidiItemError::BadAmount)
    );
}

#[test]
fn every_tool_names_its_item() {
    let c = with(&[(0, 240, 38, 100)]);
    let action = MidiItemAction::TrimOverlaps {
        id: ItemId(7),
        notes: ids(&c).into(),
    };
    assert_eq!(action.item(), ItemId(7));
}

// ── properties ─────────────────────────────────────────────────────────

proptest! {
    #[test]
    fn quantise_at_full_strength_lands_every_start_on_the_grid(
        notes in prop::collection::vec((0i64..20_000, 1i64..2000), 1..20),
        division in 1i64..1000,
        swing in 0.0f64..=1.0,
    ) {
        let grid = Grid { division, offset: 0, swing };
        let c = with(&notes.iter().map(|(s, l)| (*s, *l, 60u8, 100u8)).collect::<Vec<_>>());
        let after = c.apply(&quantize(ids(&c), grid, 1.0)).unwrap();
        for note in after.notes.values() {
            prop_assert_eq!(grid.nearest(note.start).0, note.start);
        }
    }

    #[test]
    fn half_strength_twice_is_three_quarters_once(start in 0i64..20_000, division in 2i64..1000) {
        let c = with(&[(start, 100, 60, 100)]);
        let grid = Grid::straight(division);
        let twice = c.apply(&quantize(ids(&c), grid, 0.5)).unwrap().apply(&quantize(ids(&c), grid, 0.5)).unwrap();
        let once = c.apply(&quantize(ids(&c), grid, 0.75)).unwrap();
        prop_assert!((note(&twice, 1).start - note(&once, 1).start).abs() <= 1, "within a tick of rounding");
    }

    #[test]
    fn glue_then_split_at_the_old_boundaries_restores_the_starts(lengths in prop::collection::vec(1i64..1000, 1..8)) {
        let mut at = 0;
        let mut notes = Vec::new();
        for length in &lengths {
            notes.push((at, *length, 60u8, 100u8));
            at += length;
        }
        let c = with(&notes);
        let glued = c.apply(&MidiItemAction::GlueNotes { id: ID, notes: ids(&c).into(), max_gap: 0 }).unwrap();
        prop_assert_eq!(glued.notes.len(), 1);
        let cuts: Vec<i64> = notes.iter().skip(1).map(|n| n.0).collect();
        let split = glued.apply(&MidiItemAction::SplitNotesAt { id: ID, notes: ids(&glued).into(), at: cuts, first: n(1000) }).unwrap();
        let mut got = starts(&split);
        got.sort_unstable();
        prop_assert_eq!(got, notes.iter().map(|n| n.0).collect::<Vec<_>>());
    }

    #[test]
    fn transpose_in_key_up_then_down_is_the_identity_in_the_scale(degrees in prop::collection::vec(14i32..56, 1..10), steps in -7i32..7) {
        let scale = c_major();
        let c = with(&degrees.iter().enumerate().map(|(k, d)| (k as i64 * 480, 480, scale.pitch_of(*d) as u8, 100)).collect::<Vec<_>>());
        let up = c.apply(&MidiItemAction::TransposeInKey { id: ID, notes: ids(&c).into(), scale: scale.clone(), steps }).unwrap();
        prop_assert!(up.notes.values().all(|note| scale.contains(i32::from(note.pitch))));
        let back = up.apply(&MidiItemAction::TransposeInKey { id: ID, notes: ids(&c).into(), scale: scale.clone(), steps: -steps }).unwrap();
        prop_assert_eq!(back, c);
    }
}
