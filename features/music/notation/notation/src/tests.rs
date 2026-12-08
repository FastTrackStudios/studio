//! Every action and every refusal, with plain values.

use alloc::{string::ToString, vec, vec::Vec};

use spelling::{Interval, Letter, Spelling};

use crate::*;

const PIANO: PartId = PartId(1);

fn id(n: u64) -> ElementId {
    ElementId(n)
}

fn at(bar: u32, tick: u32) -> Address {
    Address::new(PIANO, bar, 1, tick)
}

fn chart(bar: u32, tick: u32) -> Address {
    Address::new(PartId::CHART, bar, 1, tick)
}

fn note(pitch: u8, value: u8) -> Element {
    Element::Note {
        pitch,
        spelling: None,
        duration: Duration::of(value),
    }
}

fn spelt(text: &str) -> Spelling {
    Spelling::parse(text).expect("a spelling")
}

/// Four bars of 4/4, a chart part and a piano (A0 to C8).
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

/// `score()` with `actions` done, each one allowed.
fn with(actions: &[NotationAction]) -> Score {
    let mut score = score();
    for action in actions {
        score.apply(action).unwrap_or_else(|why| panic!("{action:?}: {why}"));
    }
    score
}

fn insert(n: u64, element: Element, place: Address) -> NotationAction {
    NotationAction::Insert {
        id: id(n),
        element,
        at: place,
    }
}

/// Four quarter notes C D E F in bar 1, ids 1 to 4.
fn scale() -> Score {
    with(&[
        insert(1, note(60, 4), at(1, 0)),
        insert(2, note(62, 4), at(1, 960)),
        insert(3, note(64, 4), at(1, 1920)),
        insert(4, note(65, 4), at(1, 2880)),
    ])
}

fn refused(score: &Score, action: NotationAction) -> NotationRefusal {
    let mut after = score.clone();
    let why = after.apply(&action).expect_err("refused");
    assert_eq!(&after, score, "a refusal changes nothing");
    assert_eq!(score.check(&action), Err(why.clone()), "check says what apply does");
    why
}

fn pitch_of(score: &Score, n: u64) -> (u8, Option<Spelling>) {
    match score.element(id(n)).map(|p| &p.element) {
        Some(Element::Note { pitch, spelling, .. }) => (*pitch, *spelling),
        other => panic!("not a note: {other:?}"),
    }
}

// ── values ──

#[test]
fn a_duration_is_its_ticks() {
    assert_eq!(Duration::QUARTER.ticks(), 960);
    assert_eq!(Duration::HALF.dotted().ticks(), 2880);
    assert_eq!(Duration::QUARTER.dotted().dotted().ticks(), 960 + 480 + 240);
    assert!(Duration::of(64).is_valid());
    assert!(!Duration::of(3).is_valid() && !Duration::of(128).is_valid());
}

#[test]
fn a_bar_is_as_long_as_its_meter() {
    let score = with(&[insert(1, Element::Meter { beats: 3, unit: 4 }, chart(3, 0))]);
    assert_eq!(score.bar_ticks(2), 3840);
    assert_eq!(score.bar_ticks(3), 2880);
    assert_eq!(score.bar_ticks(4), 2880, "a meter lasts until the next");
    assert_eq!(score.bar_start(4), 3840 * 2 + 2880);
}

/// The vocabulary table in the crate docs, row by row.
#[test]
fn every_element_is_kept_where_the_table_says() {
    use KeptIn::*;
    let rows: Vec<(Element, KeptIn)> = vec![
        (note(60, 4), MidiNote),
        (
            Element::Rest {
                duration: Duration::QUARTER,
            },
            PlaceEvent,
        ),
        (
            Element::Slash {
                duration: Duration::QUARTER,
            },
            PlaceEvent,
        ),
        (Element::ChordSymbol { symbol: "G7".into() }, PlaceEvent),
        (
            Element::Text {
                text: "Drums in".into(),
                above: false,
            },
            PlaceEvent,
        ),
        (
            Element::Lyric {
                syllable: "Si-".into(),
                verse: 1,
            },
            PlaceEvent,
        ),
        (Element::Clef { name: "bass".into() }, PlaceEvent),
        (Element::MultiRest { bars: 8 }, PlaceEvent),
        (Element::Tie { to: id(2) }, NoteEvent),
        (Element::Slur { to: id(2) }, NoteEvent),
        (
            Element::Tuplet {
                actual: 3,
                normal: 2,
                notes: 3,
            },
            NoteEvent,
        ),
        (Element::BeamBreak, NoteEvent),
        (Element::Articulation { name: "staccato".into() }, NoteEvent),
        (Element::Dynamic { level: "mf".into() }, NoteEvent),
        (Element::Hairpin { opening: true, ticks: 960 }, NoteEvent),
        (Element::Key { fifths: -2, minor: false }, ChartEvent),
        (Element::Meter { beats: 6, unit: 8 }, ChartEvent),
        (Element::Barline { kind: Barline::Final }, ChartEvent),
        (Element::Volta { endings: vec![1] }, ChartEvent),
        (Element::Marker { name: "segno".into() }, ChartEvent),
        (Element::LayoutBreak { kind: BreakKind::Line }, ChartEvent),
        (Element::Tempo { bpm: 96 }, TempoMap),
    ];
    for (element, kept) in rows {
        assert_eq!(element.kept_in(), kept, "{element:?}");
    }
}

#[test]
fn an_action_reads_back_as_written() {
    let action = NotationAction::Transpose {
        range: Range {
            from: at(1, 0),
            to: at(2, 0),
            parts: vec![PIANO],
        },
        interval: Interval::MAJOR_THIRD,
        mode: Transposing::Diatonic,
    };
    let json = serde_json::to_string(&action).expect("writes");
    assert!(json.contains("\"action\":\"transpose\""), "{json}");
    assert_eq!(serde_json::from_str::<NotationAction>(&json).expect("reads"), action);
}

// ── every action ──

#[test]
fn insert_puts_an_element_at_its_place() {
    let score = scale();
    assert_eq!(score.element(id(3)).map(|p| p.at), Some(at(1, 1920)));
    let chord = with(&[insert(1, note(60, 4), at(1, 0)), insert(2, note(64, 4), at(1, 0))]);
    assert_eq!(chord.elements.len(), 2, "notes starting together, as long, are a chord");
}

#[test]
fn insert_on_the_chart_part_takes_slashes_symbols_and_structure() {
    let score = with(&[
        insert(
            1,
            Element::Slash {
                duration: Duration::QUARTER,
            },
            chart(1, 0),
        ),
        insert(2, Element::ChordSymbol { symbol: "G".into() }, chart(1, 0)),
        insert(3, Element::Key { fifths: 1, minor: false }, chart(2, 0)),
        insert(4, Element::Tempo { bpm: 120 }, chart(1, 0)),
    ]);
    assert_eq!(score.elements.len(), 4);
}

#[test]
fn remove_takes_what_is_attached_and_tied_into_it() {
    let score = with(&[
        insert(1, note(60, 2), at(1, 0)),
        insert(2, note(60, 2), at(1, 1920)),
        NotationAction::Tie {
            id: id(10),
            from: id(1),
            to: id(2),
        },
        NotationAction::Attach {
            id: id(11),
            mark: Element::Articulation { name: "accent".into() },
            to: id(2),
        },
    ]);
    let mut after = score.clone();
    after.apply(&NotationAction::Remove { ids: vec![id(2)] }).expect("removed");
    assert_eq!(
        after.elements.iter().map(|p| p.id).collect::<Vec<_>>(),
        vec![id(1)],
        "the tie into it and its accent went too"
    );
}

#[test]
fn set_pitch_and_respell_change_a_note() {
    let mut score = scale();
    score
        .apply(&NotationAction::SetPitch {
            id: id(1),
            pitch: 61,
            spelling: Some(spelt("Db")),
        })
        .expect("set");
    assert_eq!(pitch_of(&score, 1), (61, Some(spelt("Db"))));
    score
        .apply(&NotationAction::Respell {
            id: id(1),
            spelling: spelt("C#"),
        })
        .expect("respelt");
    assert_eq!(pitch_of(&score, 1), (61, Some(spelt("C#"))));
}

#[test]
fn set_duration_changes_a_value() {
    let mut score = with(&[insert(1, note(60, 4), at(1, 0))]);
    score
        .apply(&NotationAction::SetDuration {
            id: id(1),
            duration: Duration::HALF.dotted(),
        })
        .expect("longer");
    assert_eq!(
        score.element(id(1)).and_then(|p| p.element.duration()),
        Some(Duration::HALF.dotted())
    );
}

#[test]
fn move_goes_over_barlines_with_what_is_attached() {
    let mut score = with(&[
        insert(1, note(60, 4), at(1, 2880)),
        NotationAction::Attach {
            id: id(2),
            mark: Element::Dynamic { level: "mf".into() },
            to: id(1),
        },
    ]);
    score
        .apply(&NotationAction::Move {
            ids: vec![id(1)],
            ticks: 1920,
        })
        .expect("moved");
    assert_eq!(score.element(id(1)).map(|p| p.at), Some(at(2, 960)));
    assert_eq!(score.element(id(2)).map(|p| p.at), Some(at(2, 960)), "the dynamic went with it");
}

#[test]
fn set_voice_moves_notes_to_another_voice() {
    let mut score = with(&[
        insert(1, note(60, 2), at(1, 0)),
        insert(2, note(55, 1), Address::new(PIANO, 1, 2, 0)),
    ]);
    score
        .apply(&NotationAction::SetVoice {
            ids: vec![id(2)],
            voice: 3,
        })
        .expect("voice 3");
    assert_eq!(score.element(id(2)).map(|p| p.at.voice), Some(3));
}

#[test]
fn tie_joins_a_note_to_the_same_pitch_straight_after() {
    let score = with(&[
        insert(1, note(60, 4), at(1, 2880)),
        insert(2, note(60, 4), at(2, 0)),
        NotationAction::Tie {
            id: id(3),
            from: id(1),
            to: id(2),
        },
    ]);
    assert_eq!(
        score.element(id(3)).map(|p| (p.on, p.element.clone())),
        Some((Some(id(1)), Element::Tie { to: id(2) })),
        "over the barline"
    );
}

#[test]
fn slur_runs_forward_over_notes() {
    let score = scale();
    let mut slurred = score.clone();
    slurred
        .apply(&NotationAction::Slur {
            id: id(9),
            from: id(1),
            to: id(4),
        })
        .expect("slurred");
    assert_eq!(slurred.element(id(9)).map(|p| p.element.clone()), Some(Element::Slur { to: id(4) }));
}

#[test]
fn make_tuplet_lays_three_eighths_in_a_quarter() {
    let mut score = with(&[
        insert(1, note(60, 8), at(1, 0)),
        insert(2, note(62, 8), at(1, 480)),
        insert(3, note(64, 8), at(1, 960)),
        insert(4, note(65, 2), at(1, 1920)),
    ]);
    score
        .apply(&NotationAction::MakeTuplet {
            id: id(9),
            ids: vec![id(1), id(2), id(3)],
            actual: 3,
            normal: 2,
        })
        .expect("a triplet");
    let places: Vec<u32> = [1, 2, 3].iter().filter_map(|n| score.element(id(*n))).map(|p| p.at.at).collect();
    assert_eq!(places, vec![0, 320, 640], "a triplet eighth is 320 ticks");
    // The beat it frees takes a quarter.
    score.apply(&insert(5, note(67, 4), at(1, 960))).expect("fits after the triplet");
}

#[test]
fn set_beam_breaks_and_joins_again() {
    let mut score = scale();
    score
        .apply(&NotationAction::SetBeam {
            id: id(9),
            on: id(3),
            breaks: true,
        })
        .expect("broken");
    assert!(
        score
            .elements
            .iter()
            .any(|p| p.on == Some(id(3)) && p.element == Element::BeamBreak)
    );
    score
        .apply(&NotationAction::SetBeam {
            id: id(9),
            on: id(3),
            breaks: false,
        })
        .expect("joined");
    assert!(!score.elements.iter().any(|p| p.element == Element::BeamBreak));
}

#[test]
fn attach_puts_a_mark_on_a_note() {
    let mut score = scale();
    for (n, mark) in [
        (10, Element::Articulation { name: "staccato".into() }),
        (
            11,
            Element::Lyric {
                syllable: "Si-".into(),
                verse: 1,
            },
        ),
        (
            12,
            Element::Hairpin {
                opening: true,
                ticks: 1920,
            },
        ),
        (
            13,
            Element::Text {
                text: "rit.".into(),
                above: true,
            },
        ),
    ] {
        score
            .apply(&NotationAction::Attach {
                id: id(n),
                mark,
                to: id(2),
            })
            .expect("attached");
    }
    assert_eq!(score.elements.iter().filter(|p| p.on == Some(id(2))).count(), 4);
}

#[test]
fn transpose_chromatic_respells_by_the_interval() {
    let mut score = with(&[
        insert(
            1,
            Element::Note {
                pitch: 61,
                spelling: Some(spelt("Db")),
                duration: Duration::HALF,
            },
            at(1, 0),
        ),
        insert(2, note(62, 2), at(1, 1920)),
        insert(3, note(64, 4), at(2, 0)),
    ]);
    let range = Range {
        from: at(1, 0),
        to: at(2, 0),
        parts: Vec::new(),
    };
    score
        .apply(&NotationAction::Transpose {
            range,
            interval: Interval::MAJOR_THIRD,
            mode: Transposing::Chromatic,
        })
        .expect("up a third");
    assert_eq!(pitch_of(&score, 1), (65, Some(spelt("F"))), "Db up a major third is F");
    assert_eq!(pitch_of(&score, 2), (66, None));
    assert_eq!(pitch_of(&score, 3), (64, None), "bar 2 is outside the range");
}

#[test]
fn transpose_diatonic_stays_in_the_key() {
    // In G: C D E F#, a third up along the key: E F# G A.
    let mut score = with(&[
        insert(9, Element::Key { fifths: 1, minor: false }, chart(1, 0)),
        insert(1, note(60, 4), at(1, 0)),
        insert(2, note(62, 4), at(1, 960)),
        insert(3, note(64, 4), at(1, 1920)),
        insert(
            4,
            Element::Note {
                pitch: 66,
                spelling: Some(spelt("F#")),
                duration: Duration::QUARTER,
            },
            at(1, 2880),
        ),
    ]);
    score
        .apply(&NotationAction::Transpose {
            range: Range {
                from: at(1, 0),
                to: at(2, 0),
                parts: Vec::new(),
            },
            interval: Interval::new(2, 4),
            mode: Transposing::Diatonic,
        })
        .expect("a third along G");
    assert_eq!([1, 2, 3, 4].map(|n| pitch_of(&score, n).0), [64, 66, 67, 69]);
    assert_eq!(pitch_of(&score, 4).1, Some(Spelling::new(Letter::A, 0)));
}

#[test]
fn paste_lays_a_clip_in_with_new_ids() {
    let clip = Clip {
        elements: vec![
            Clipped {
                after: 0,
                voice: 1,
                element: note(60, 2),
            },
            Clipped {
                after: 1920,
                voice: 1,
                element: note(67, 2),
            },
            Clipped {
                after: 3840,
                voice: 1,
                element: note(72, 1),
            },
        ],
    };
    let mut score = score();
    score
        .apply(&NotationAction::Paste {
            at: at(2, 0),
            clip,
            first: id(100),
        })
        .expect("pasted");
    assert_eq!(score.element(id(101)).map(|p| p.at), Some(at(2, 1920)));
    assert_eq!(score.element(id(102)).map(|p| p.at), Some(at(3, 0)), "over the barline");
}

#[test]
fn set_break_puts_one_break_after_a_bar() {
    let mut score = score();
    score
        .apply(&NotationAction::SetBreak {
            id: id(1),
            bar: 2,
            kind: Some(BreakKind::Line),
        })
        .expect("a line break");
    score
        .apply(&NotationAction::SetBreak {
            id: id(2),
            bar: 2,
            kind: Some(BreakKind::Page),
        })
        .expect("a page break instead");
    assert_eq!(score.elements.len(), 1);
    score
        .apply(&NotationAction::SetBreak {
            id: id(3),
            bar: 2,
            kind: None,
        })
        .expect("none");
    assert!(score.elements.is_empty());
}

#[test]
fn insert_and_delete_bars_move_what_comes_after() {
    let mut score = with(&[insert(1, note(60, 1), at(2, 0)), insert(2, note(62, 1), at(3, 0))]);
    score.apply(&NotationAction::InsertBars { after: 1, count: 2 }).expect("two bars");
    assert_eq!((score.bars, score.element(id(1)).map(|p| p.at.bar)), (6, Some(4)));
    score
        .apply(&NotationAction::DeleteBars { from: 4, count: 1 })
        .expect("one bar gone");
    assert_eq!(
        (score.bars, score.element(id(1)), score.element(id(2)).map(|p| p.at.bar)),
        (5, None, Some(4))
    );
}

#[test]
fn parts_are_added_removed_and_transposed() {
    let clarinet = Part {
        id: PartId(2),
        name: "Clarinet in Bb".into(),
        range: (50, 94),
        transposition: 0,
        chart_only: false,
    };
    let mut score = with(&[NotationAction::AddPart { part: clarinet }]);
    score
        .apply(&NotationAction::SetTransposition {
            part: PartId(2),
            semitones: 2,
        })
        .expect("in Bb");
    assert_eq!(score.part(PartId(2)).map(|p| p.transposition), Some(2));
    score
        .apply(&insert(1, note(60, 1), Address::new(PartId(2), 1, 1, 0)))
        .expect("a note");
    score.apply(&NotationAction::RemovePart { part: PartId(2) }).expect("gone");
    assert!(score.part(PartId(2)).is_none() && score.elements.is_empty(), "with its notes");
}

// ── every refusal ──

#[test]
fn what_isnt_there_is_refused() {
    let score = scale();
    assert_eq!(
        refused(&score, NotationAction::Remove { ids: vec![id(99)] }),
        NotationRefusal::NoSuchElement { id: id(99) }
    );
    assert_eq!(
        refused(&score, insert(9, note(60, 4), Address::new(PartId(7), 1, 1, 0))),
        NotationRefusal::NoSuchPart { part: PartId(7) }
    );
    assert_eq!(
        refused(&score, insert(9, note(60, 4), at(5, 0))),
        NotationRefusal::NoSuchBar { bar: 5 }
    );
    assert_eq!(
        refused(&score, insert(9, note(60, 4), Address::new(PIANO, 1, 5, 0))),
        NotationRefusal::NoSuchVoice { voice: 5 }
    );
    assert_eq!(
        refused(&score, insert(1, note(60, 4), at(2, 0))),
        NotationRefusal::IdTaken { id: id(1) }
    );
    assert_eq!(
        refused(&score, NotationAction::AddPart { part: Part::chart() }),
        NotationRefusal::PartTaken { part: PartId::CHART }
    );
    assert_eq!(
        refused(
            &score,
            NotationAction::Move {
                ids: vec![id(1)],
                ticks: -1
            }
        ),
        NotationRefusal::NoSuchBar { bar: 0 }
    );
}

#[test]
fn a_bar_too_full_is_refused() {
    let score = with(&[insert(1, note(60, 2), at(1, 0))]);
    assert_eq!(
        refused(&score, insert(2, note(62, 1), at(1, 1920))),
        NotationRefusal::DoesNotFit { bar: 1, over_by: 1920 }
    );
    assert_eq!(
        refused(
            &score,
            NotationAction::SetDuration {
                id: id(1),
                duration: Duration::of(1).dotted()
            }
        ),
        NotationRefusal::DoesNotFit { bar: 1, over_by: 1920 }
    );
    let three = with(&[insert(1, note(60, 1), at(2, 0))]);
    assert_eq!(
        refused(&three, insert(9, Element::Meter { beats: 3, unit: 4 }, chart(2, 0))),
        NotationRefusal::DoesNotFit { bar: 2, over_by: 960 },
        "a meter that the bar's notes don't fit"
    );
}

#[test]
fn two_things_at_once_in_a_voice_are_refused() {
    let score = with(&[insert(1, note(60, 2), at(1, 0))]);
    assert_eq!(
        refused(&score, insert(2, note(62, 4), at(1, 960))),
        NotationRefusal::VoiceFull { bar: 1, voice: 1 }
    );
    assert_eq!(
        refused(&score, insert(2, note(64, 4), at(1, 0))),
        NotationRefusal::VoiceFull { bar: 1, voice: 1 },
        "a chord's notes are as long"
    );
    assert_eq!(
        refused(&score, insert(2, Element::Rest { duration: Duration::HALF }, at(1, 0))),
        NotationRefusal::VoiceFull { bar: 1, voice: 1 }
    );
}

#[test]
fn a_place_or_meter_outside_the_bar_is_refused() {
    let score = score();
    assert_eq!(
        refused(&score, insert(1, note(60, 4), at(1, 3840))),
        NotationRefusal::NotInMeter { bar: 1, at: 3840 }
    );
    assert_eq!(
        refused(&score, insert(1, Element::Meter { beats: 3, unit: 4 }, chart(2, 960))),
        NotationRefusal::NotInMeter { bar: 2, at: 960 }
    );
    assert_eq!(
        refused(&score, insert(1, Element::Meter { beats: 3, unit: 5 }, chart(2, 0))),
        NotationRefusal::NotAMeter { beats: 3, unit: 5 }
    );
    assert_eq!(
        refused(&score, insert(1, Element::Meter { beats: 0, unit: 4 }, chart(2, 0))),
        NotationRefusal::NotAMeter { beats: 0, unit: 4 }
    );
    assert_eq!(refused(&score, insert(1, note(60, 3), at(1, 0))), NotationRefusal::NotADuration);
}

#[test]
fn a_tuplet_that_isnt_whole_is_refused() {
    let score = with(&[
        insert(1, note(60, 8), at(1, 0)),
        insert(2, note(62, 8), at(1, 480)),
        insert(3, note(64, 4), at(1, 1920)),
    ]);
    let incomplete = NotationRefusal::TupletIncomplete { actual: 3, normal: 2 };
    assert_eq!(
        refused(
            &score,
            NotationAction::MakeTuplet {
                id: id(9),
                ids: vec![id(1)],
                actual: 3,
                normal: 2
            }
        ),
        incomplete,
        "one note"
    );
    assert_eq!(
        refused(
            &score,
            NotationAction::MakeTuplet {
                id: id(9),
                ids: vec![id(1), id(3)],
                actual: 3,
                normal: 2
            }
        ),
        incomplete,
        "not one after another"
    );
    assert_eq!(
        refused(
            &score,
            NotationAction::MakeTuplet {
                id: id(9),
                ids: vec![id(1), id(2)],
                actual: 7,
                normal: 4
            }
        ),
        NotationRefusal::TupletIncomplete { actual: 7, normal: 4 },
        "960 ticks don't split in sevenths"
    );
}

#[test]
fn notes_in_the_chart_part_and_structure_in_a_part_are_refused() {
    let score = score();
    assert_eq!(
        refused(&score, insert(1, note(60, 4), chart(1, 0))),
        NotationRefusal::PartIsChartOnly { part: PartId::CHART }
    );
    assert_eq!(
        refused(&score, NotationAction::RemovePart { part: PartId::CHART }),
        NotationRefusal::PartIsChartOnly { part: PartId::CHART }
    );
    assert_eq!(
        refused(&score, insert(1, Element::Key { fifths: 2, minor: false }, at(1, 0))),
        NotationRefusal::BelongsToChart
    );
}

#[test]
fn a_note_its_instrument_cant_play_is_refused() {
    let score = scale();
    let out = NotationRefusal::OutOfRange {
        instrument: "Piano".to_string(),
        pitch: 110,
    };
    assert_eq!(refused(&score, insert(9, note(110, 4), at(2, 0))), out);
    assert_eq!(
        refused(
            &score,
            NotationAction::SetPitch {
                id: id(1),
                pitch: 110,
                spelling: None
            }
        ),
        out
    );
    let range = Range {
        from: at(1, 0),
        to: at(2, 0),
        parts: Vec::new(),
    };
    assert_eq!(
        refused(
            &score,
            NotationAction::Transpose {
                range,
                interval: Interval::for_semitones(48),
                mode: Transposing::Chromatic
            }
        ),
        NotationRefusal::OutOfRange {
            instrument: "Piano".to_string(),
            pitch: 110
        },
        "D4 four octaves up is past C8"
    );
}

#[test]
fn a_spelling_that_isnt_the_pitch_is_refused() {
    let score = scale();
    assert_eq!(
        refused(
            &score,
            NotationAction::Respell {
                id: id(1),
                spelling: spelt("D")
            }
        ),
        NotationRefusal::CannotSpell {
            pitch: 60,
            spelling: spelt("D")
        }
    );
    assert_eq!(
        refused(
            &score,
            NotationAction::SetPitch {
                id: id(1),
                pitch: 61,
                spelling: Some(spelt("C"))
            }
        ),
        NotationRefusal::CannotSpell {
            pitch: 61,
            spelling: spelt("C")
        }
    );
}

#[test]
fn what_needs_a_note_is_refused_on_anything_else() {
    let score = with(&[
        insert(1, note(60, 4), at(1, 0)),
        insert(2, Element::ChordSymbol { symbol: "C".into() }, chart(1, 0)),
        insert(3, note(62, 4), at(1, 960)),
    ]);
    assert_eq!(
        refused(
            &score,
            NotationAction::Respell {
                id: id(2),
                spelling: spelt("C")
            }
        ),
        NotationRefusal::NotANote { id: id(2) }
    );
    assert_eq!(
        refused(
            &score,
            NotationAction::SetDuration {
                id: id(2),
                duration: Duration::HALF
            }
        ),
        NotationRefusal::NotANote { id: id(2) }
    );
    assert_eq!(
        refused(
            &score,
            NotationAction::Attach {
                id: id(9),
                mark: Element::Dynamic { level: "p".into() },
                to: id(2)
            }
        ),
        NotationRefusal::NotANote { id: id(2) }
    );
    assert_eq!(
        refused(&score, insert(9, Element::Articulation { name: "accent".into() }, at(1, 0))),
        NotationRefusal::MustBeAttached
    );
    assert_eq!(
        refused(
            &score,
            NotationAction::Attach {
                id: id(9),
                mark: Element::Clef { name: "bass".into() },
                to: id(1)
            }
        ),
        NotationRefusal::CannotAttach
    );
    assert_eq!(
        refused(
            &score,
            NotationAction::Tie {
                id: id(9),
                from: id(1),
                to: id(3)
            }
        ),
        NotationRefusal::CannotTie { from: id(1), to: id(3) },
        "not the same pitch"
    );
    assert_eq!(
        refused(
            &score,
            NotationAction::Slur {
                id: id(9),
                from: id(3),
                to: id(1)
            }
        ),
        NotationRefusal::CannotSlur,
        "backwards"
    );
}

#[test]
fn the_last_bar_is_kept() {
    let score = score();
    assert_eq!(
        refused(&score, NotationAction::DeleteBars { from: 1, count: 4 }),
        NotationRefusal::LastBar
    );
    assert_eq!(
        refused(&score, NotationAction::DeleteBars { from: 3, count: 3 }),
        NotationRefusal::NoSuchBar { bar: 5 }
    );
}
