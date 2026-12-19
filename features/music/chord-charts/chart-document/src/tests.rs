use alloc::{string::ToString, vec, vec::Vec};

use marker::MarkId;

use crate::{
    Bar, BarId, ChartDocument, ChartDocumentAction as A, ChartDocumentError as E, Chord, ChordId, Event, Header, Length, Marks, Meter,
    Push, Section, SectionId,
};

fn chord(id: u64, symbol: &str) -> Chord {
    Chord {
        id: ChordId(id),
        symbol: symbol.to_string(),
        length: Length::default(),
        push: None,
        marks: Marks::default(),
        cue: None,
    }
}

fn bar(id: u64, chords: &[(u64, &str)]) -> Bar {
    Bar {
        id: BarId(id),
        events: chords.iter().map(|(id, symbol)| Event::Chord(chord(*id, symbol))).collect(),
        meter: None,
        before: Vec::new(),
    }
}

/// A verse (region 7) of two bars and a chorus (region 8) of one.
fn chart() -> ChartDocument {
    ChartDocument {
        header: Header {
            title: "Steady".to_string(),
            key: Some("G".to_string()),
            tempo: Some(92.0),
            meter: (4, 4),
            ..Header::default()
        },
        sections: vec![
            Section {
                id: SectionId(1),
                region: MarkId(7),
                note: None,
                key: None,
                bars: vec![bar(10, &[(100, "G")]), bar(11, &[(101, "C"), (102, "D")])],
                after: Vec::new(),
            },
            Section {
                id: SectionId(2),
                region: MarkId(8),
                note: None,
                key: None,
                bars: vec![bar(12, &[(103, "Em")])],
                after: Vec::new(),
            },
        ],
    }
}

fn symbols(chart: &ChartDocument) -> Vec<(u64, &str)> {
    chart.chords().map(|(bar, chord)| (bar.id.0, chord.symbol.as_str())).collect()
}

#[test]
fn a_chords_push_and_its_marks_are_fields_of_their_own() {
    let pushed = chart()
        .apply(&A::SetPush {
            chord: ChordId(102),
            push: Some(Push::eighth()),
        })
        .expect("chord 102 is there");
    let accented = pushed
        .apply(&A::SetMarks {
            chord: ChordId(102),
            marks: Marks {
                accent: true,
                ..Marks::default()
            },
        })
        .expect("and still");
    let (_, d) = accented.chords().find(|(_, c)| c.id == ChordId(102)).expect("chord 102");
    assert_eq!(
        (d.symbol.as_str(), d.push.clone(), d.marks.accent),
        ("D", Some(Push::eighth()), true),
        "one edit kept the other"
    );
    let renamed = accented
        .apply(&A::SetChordSymbol {
            chord: ChordId(102),
            symbol: "D/F#".to_string(),
        })
        .expect("renamed");
    let (_, d) = renamed.chords().find(|(_, c)| c.id == ChordId(102)).expect("chord 102");
    assert_eq!((d.symbol.as_str(), d.push.is_some(), d.marks.accent), ("D/F#", true, true));
    let lengthened = renamed
        .apply(&A::SetChordLength {
            chord: ChordId(102),
            length: Length("_2".to_string()),
        })
        .expect("lengthened");
    let cued = lengthened
        .apply(&A::SetCue {
            chord: ChordId(102),
            cue: Some("Band in".to_string()),
        })
        .expect("cued");
    let (_, d) = cued.chords().find(|(_, c)| c.id == ChordId(102)).expect("chord 102");
    assert_eq!((d.length.0.as_str(), d.cue.as_deref()), ("_2", Some("Band in")));
}

#[test]
fn a_bar_added_before_another_leaves_every_id_as_it_was() {
    let added = chart()
        .apply(&A::AddBar {
            section: SectionId(1),
            after: None,
            bar: bar(20, &[(200, "Am")]),
        })
        .expect("added first");
    assert_eq!(symbols(&added), [(20, "Am"), (10, "G"), (11, "C"), (11, "D"), (12, "Em")]);
    let after = added
        .apply(&A::AddBar {
            section: SectionId(1),
            after: Some(BarId(11)),
            bar: bar(21, &[]),
        })
        .expect("added after bar 11");
    assert_eq!(after.sections[0].bars.iter().map(|b| b.id.0).collect::<Vec<_>>(), [20, 10, 11, 21]);
    let removed = after.apply(&A::RemoveBar { bar: BarId(10) }).expect("bar 10 is there");
    assert_eq!(removed.sections[0].bars.iter().map(|b| b.id.0).collect::<Vec<_>>(), [20, 11, 21]);
}

#[test]
fn chords_are_added_and_taken_out_by_id() {
    let added = chart()
        .apply(&A::AddChord {
            bar: BarId(10),
            after: Some(ChordId(100)),
            chord: chord(104, "Bm"),
        })
        .expect("added");
    assert_eq!(symbols(&added)[..2], [(10, "G"), (10, "Bm")]);
    let first = added
        .apply(&A::AddChord {
            bar: BarId(10),
            after: None,
            chord: chord(105, "A"),
        })
        .expect("first");
    assert_eq!(symbols(&first)[..3], [(10, "A"), (10, "G"), (10, "Bm")]);
    let removed = first.apply(&A::RemoveChord { chord: ChordId(100) }).expect("there");
    assert_eq!(symbols(&removed)[..2], [(10, "A"), (10, "Bm")]);
}

#[test]
fn a_bar_typed_as_text_sets_its_events() {
    let events = vec![
        Event::Chord(chord(101, "C")),
        Event::Rest {
            length: Length("_2".to_string()),
        },
        Event::Raw { text: "%".to_string() },
    ];
    let typed = chart()
        .apply(&A::SetBarEvents {
            bar: BarId(11),
            events: events.clone(),
        })
        .expect("bar 11");
    assert_eq!(typed.sections[0].bars[1].events, events);
    let before = typed
        .apply(&A::SetBarBefore {
            bar: BarId(11),
            before: vec!["dyn mf".to_string()],
        })
        .expect("bar 11");
    assert_eq!(before.sections[0].bars[1].before, ["dyn mf"]);
    let meter = Meter {
        numerator: 3,
        denominator: 4,
        once: true,
    };
    let metered = before
        .apply(&A::SetBarMeter {
            bar: BarId(11),
            meter: Some(meter),
        })
        .expect("bar 11");
    assert_eq!(metered.sections[0].bars[1].meter, Some(meter));
}

#[test]
fn sections_are_added_removed_and_noted_by_id() {
    let bridge = Section {
        id: SectionId(3),
        region: MarkId(9),
        note: None,
        key: None,
        bars: vec![bar(30, &[(300, "C")])],
        after: Vec::new(),
    };
    let added = chart()
        .apply(&A::AddSection {
            after: Some(SectionId(1)),
            section: bridge,
        })
        .expect("added");
    assert_eq!(added.sections.iter().map(|s| s.region.0).collect::<Vec<_>>(), [7, 9, 8]);
    let noted = added
        .apply(&A::SetSectionNote {
            section: SectionId(3),
            note: Some("keys only".to_string()),
        })
        .expect("noted");
    let keyed = noted
        .apply(&A::SetSectionKey {
            section: SectionId(3),
            key: Some("A".to_string()),
        })
        .expect("keyed");
    assert_eq!(
        (keyed.sections[1].note.as_deref(), keyed.sections[1].key.as_deref()),
        (Some("keys only"), Some("A"))
    );
    let removed = keyed.apply(&A::RemoveSection { section: SectionId(1) }).expect("removed");
    assert_eq!(removed.sections.iter().map(|s| s.id.0).collect::<Vec<_>>(), [3, 2]);
    let headed = removed
        .apply(&A::SetHeader {
            header: Header {
                title: "Steady Ground".to_string(),
                ..Header::default()
            },
        })
        .expect("any header");
    assert_eq!(headed.header.title, "Steady Ground");
}

#[test]
fn what_isnt_there_is_refused_and_nothing_changes() {
    let c = chart();
    assert_eq!(
        c.apply(&A::SetPush {
            chord: ChordId(9),
            push: None
        }),
        Err(E::NoSuchChord { chord: ChordId(9) })
    );
    assert_eq!(c.apply(&A::RemoveBar { bar: BarId(9) }), Err(E::NoSuchBar { bar: BarId(9) }));
    assert_eq!(
        c.apply(&A::RemoveSection { section: SectionId(9) }),
        Err(E::NoSuchSection { section: SectionId(9) })
    );
    assert_eq!(
        c.apply(&A::AddBar {
            section: SectionId(1),
            after: Some(BarId(9)),
            bar: bar(20, &[])
        }),
        Err(E::NoSuchBar { bar: BarId(9) })
    );
    assert_eq!(
        c.apply(&A::AddChord {
            bar: BarId(10),
            after: Some(ChordId(9)),
            chord: chord(104, "A")
        }),
        Err(E::NoSuchChord { chord: ChordId(9) })
    );
    assert_eq!(
        c.apply(&A::SetSectionNote {
            section: SectionId(9),
            note: None
        }),
        Err(E::NoSuchSection { section: SectionId(9) })
    );
}

#[test]
fn an_id_already_there_is_refused() {
    let c = chart();
    assert_eq!(
        c.apply(&A::AddBar {
            section: SectionId(1),
            after: None,
            bar: bar(12, &[])
        }),
        Err(E::BarExists { bar: BarId(12) })
    );
    assert_eq!(
        c.apply(&A::AddChord {
            bar: BarId(10),
            after: None,
            chord: chord(103, "A")
        }),
        Err(E::ChordExists { chord: ChordId(103) })
    );
    let again = Section {
        id: SectionId(2),
        region: MarkId(9),
        note: None,
        key: None,
        bars: vec![bar(40, &[])],
        after: Vec::new(),
    };
    assert_eq!(
        c.apply(&A::AddSection {
            after: None,
            section: again
        }),
        Err(E::SectionExists { section: SectionId(2) })
    );
    let stolen = vec![Event::Chord(chord(103, "Em"))];
    assert_eq!(
        c.apply(&A::SetBarEvents {
            bar: BarId(10),
            events: stolen
        }),
        Err(E::ChordExists { chord: ChordId(103) }),
        "chord 103 is bar 12's"
    );
}

#[test]
fn a_chord_has_a_symbol_and_a_section_a_bar() {
    let c = chart();
    assert_eq!(
        c.apply(&A::SetChordSymbol {
            chord: ChordId(100),
            symbol: " ".to_string()
        }),
        Err(E::NoSymbol)
    );
    assert_eq!(
        c.apply(&A::AddChord {
            bar: BarId(10),
            after: None,
            chord: chord(104, "")
        }),
        Err(E::NoSymbol)
    );
    assert_eq!(
        c.apply(&A::SetBarEvents {
            bar: BarId(10),
            events: vec![Event::Chord(chord(100, ""))]
        }),
        Err(E::NoSymbol)
    );
    assert_eq!(
        c.apply(&A::RemoveBar { bar: BarId(12) }),
        Err(E::LastBar { bar: BarId(12) }),
        "the chorus's only bar"
    );
}

#[test]
fn new_ids_are_made_past_the_largest() {
    assert_eq!(chart().largest_id(), 103);
    assert_eq!(ChartDocument::default().largest_id(), 0);
}

#[test]
fn it_reads_and_writes_as_json() {
    let c = chart()
        .apply(&A::SetPush {
            chord: ChordId(101),
            push: Some(Push::eighth()),
        })
        .expect("there");
    let text = serde_json::to_string(&c).expect("writes");
    assert_eq!(serde_json::from_str::<ChartDocument>(&text).expect("reads"), c);
    let action: A = serde_json::from_str(r#"{"action":"set_push","chord":7,"push":{"early":true,"amount":"'"}}"#).expect("an action");
    assert_eq!(
        action,
        A::SetPush {
            chord: ChordId(7),
            push: Some(Push::eighth())
        }
    );
}
