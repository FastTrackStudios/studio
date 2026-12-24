use alloc::{
    string::{String, ToString},
    vec,
    vec::Vec,
};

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
                link: None,
            },
            Section {
                id: SectionId(2),
                region: MarkId(8),
                note: None,
                key: None,
                bars: vec![bar(12, &[(103, "Em")])],
                after: Vec::new(),
                link: None,
            },
        ],
        contents: Vec::new(),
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
        link: None,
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
        link: None,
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

fn chord_at(chart: &ChartDocument, section: u64, bar: usize) -> String {
    let section = chart.section(SectionId(section)).expect("the section");
    chart.bars_of(section)[bar]
        .events
        .iter()
        .find_map(|event| match event {
            Event::Chord(chord) => Some(chord.symbol.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

/// The chart with a third section, a second chorus linked to the first.
fn linked() -> ChartDocument {
    let second = Section {
        id: SectionId(3),
        region: MarkId(9),
        note: None,
        key: None,
        bars: vec![bar(30, &[(300, "B")])],
        link: None,
        after: Vec::new(),
    };
    let with_it = chart()
        .apply(&A::AddSection {
            after: Some(SectionId(2)),
            section: second,
        })
        .expect("added");
    with_it
        .apply(&A::LinkSection {
            section: SectionId(3),
            to: SectionId(2),
            content: crate::ContentId(50),
        })
        .expect("linked")
}

#[test]
fn a_linked_section_plays_its_contents_bars_and_editing_either_edits_both() {
    let chart = linked();
    assert_eq!(chord_at(&chart, 3, 0), "Em", "the second chorus is the first's bars");
    assert!(chart.section(SectionId(3)).expect("there").bars.is_empty(), "its own bars gone");
    let edited = chart
        .apply(&A::SetChordSymbol {
            chord: ChordId(103),
            symbol: "Em7".to_string(),
        })
        .expect("the content's chord");
    assert_eq!(
        (chord_at(&edited, 2, 0), chord_at(&edited, 3, 0)),
        ("Em7".to_string(), "Em7".to_string()),
        "both"
    );
    let longer = edited
        .apply(&A::AddBar {
            section: SectionId(3),
            after: Some(BarId(12)),
            bar: bar(31, &[(301, "C")]),
        })
        .expect("a bar more");
    assert_eq!(
        longer.bars_of(longer.section(SectionId(2)).expect("there")).len(),
        2,
        "the first chorus grew too"
    );
    assert_eq!(longer.home_of(crate::ContentId(50)), Some(SectionId(2)));
}

#[test]
fn an_override_is_this_occurrences_own_and_unlink_makes_a_copy() {
    let chart = linked();
    let own = bar(40, &[(400, "G")]);
    let overridden = chart
        .apply(&A::SetOverride {
            section: SectionId(3),
            bar: 0,
            with: Some(own),
        })
        .expect("its own bar 1");
    assert_eq!(
        (chord_at(&overridden, 2, 0), chord_at(&overridden, 3, 0)),
        ("Em".to_string(), "G".to_string())
    );
    let pushed = overridden
        .apply(&A::SetPush {
            chord: ChordId(400),
            push: Some(Push::eighth()),
        })
        .expect("the override's chord");
    assert!(
        pushed.chords().any(|(_, c)| c.id == ChordId(400) && c.push.is_some()),
        "a push only this time"
    );
    let cleared = pushed
        .apply(&A::SetOverride {
            section: SectionId(3),
            bar: 0,
            with: None,
        })
        .expect("cleared");
    assert_eq!(chord_at(&cleared, 3, 0), "Em", "the content's again");
    let unlinked = overridden
        .apply(&A::Unlink {
            section: SectionId(3),
            first_id: 1000,
        })
        .expect("unlinked");
    let copy = unlinked.section(SectionId(3)).expect("there");
    assert!(copy.link.is_none());
    assert_eq!(
        copy.bars.iter().map(|b| b.id.0).collect::<Vec<_>>(),
        [1000],
        "new ids from first_id"
    );
    assert_eq!(chord_at(&unlinked, 3, 0), "G", "with its override");
    let apart = unlinked
        .apply(&A::SetChordSymbol {
            chord: ChordId(103),
            symbol: "Em9".to_string(),
        })
        .expect("the first chorus");
    assert_eq!(
        (chord_at(&apart, 2, 0), chord_at(&apart, 3, 0)),
        ("Em9".to_string(), "G".to_string()),
        "apart now"
    );
}

#[test]
fn links_are_refused_where_they_cant_be() {
    let chart = linked();
    assert_eq!(
        chart.apply(&A::LinkSection {
            section: SectionId(1),
            to: SectionId(1),
            content: crate::ContentId(60)
        }),
        Err(E::LinkedToItself { section: SectionId(1) })
    );
    assert_eq!(
        chart.apply(&A::Unlink {
            section: SectionId(1),
            first_id: 1000
        }),
        Err(E::NotLinked { section: SectionId(1) })
    );
    assert_eq!(
        chart.apply(&A::SetOverride {
            section: SectionId(2),
            bar: 0,
            with: None
        }),
        Err(E::TheContent { section: SectionId(2) }),
        "the first chorus is the content"
    );
    assert_eq!(
        chart.apply(&A::SetOverride {
            section: SectionId(3),
            bar: 5,
            with: None
        }),
        Err(E::NoSuchContentBar { bar: 5 })
    );
    assert_eq!(
        chart.apply(&A::SetOverride {
            section: SectionId(1),
            bar: 0,
            with: None
        }),
        Err(E::NotLinked { section: SectionId(1) })
    );
    let fresh = chart
        .apply(&A::LinkSection {
            section: SectionId(1),
            to: SectionId(2),
            content: crate::ContentId(50),
        })
        .expect("to a linked one: its content");
    assert_eq!(fresh.contents.len(), 1, "no second content");
    let other = Section {
        id: SectionId(4),
        region: MarkId(10),
        note: None,
        key: None,
        bars: vec![bar(60, &[(600, "A")])],
        link: None,
        after: Vec::new(),
    };
    let four = chart
        .apply(&A::AddSection {
            after: None,
            section: other,
        })
        .expect("added");
    assert_eq!(
        four.apply(&A::LinkSection {
            section: SectionId(1),
            to: SectionId(4),
            content: crate::ContentId(50)
        }),
        Err(E::ContentExists {
            content: crate::ContentId(50)
        })
    );
}

#[test]
fn removing_every_linked_section_drops_their_content() {
    let chart = linked();
    let one = chart.apply(&A::RemoveSection { section: SectionId(3) }).expect("removed");
    assert_eq!(one.contents.len(), 1, "the first chorus still links it");
    let none = one.apply(&A::RemoveSection { section: SectionId(2) }).expect("removed");
    assert!(none.contents.is_empty());
    assert_eq!(
        chart.largest_id(),
        103,
        "the linked section's own bars went; the content's are counted"
    );
}

#[test]
fn a_section_moves_before_another_or_to_the_end() {
    let three = linked();
    let order = |chart: &ChartDocument| chart.sections.iter().map(|s| s.id.0).collect::<Vec<_>>();
    let moved = three
        .apply(&A::MoveSection {
            section: SectionId(2),
            before: Some(SectionId(1)),
        })
        .expect("the chorus first");
    assert_eq!(order(&moved), [2, 1, 3]);
    let last = moved
        .apply(&A::MoveSection {
            section: SectionId(2),
            before: None,
        })
        .expect("to the end");
    assert_eq!(order(&last), [1, 3, 2]);
    assert_eq!(
        last.home_of(crate::ContentId(50)),
        Some(SectionId(3)),
        "the first linked section now comes first: it's the content"
    );
    assert!(
        three
            .apply(&A::MoveSection {
                section: SectionId(9),
                before: None
            })
            .is_err()
    );
}

#[test]
fn an_override_keeps_to_its_bar_when_the_content_gains_or_loses_one() {
    let overridden = linked()
        .apply(&A::SetOverride {
            section: SectionId(3),
            bar: 0,
            with: Some(bar(40, &[(400, "G")])),
        })
        .expect("its own bar 1");
    let earlier = overridden
        .apply(&A::AddBar {
            section: SectionId(2),
            after: None,
            bar: bar(31, &[(301, "C")]),
        })
        .expect("a bar before it");
    let overrides = |chart: &ChartDocument| -> Vec<usize> {
        chart
            .section(SectionId(3))
            .and_then(|s| s.link.as_ref())
            .map(|l| l.overrides.iter().map(|o| o.bar).collect())
            .unwrap_or_default()
    };
    assert_eq!(overrides(&earlier), [1], "the overridden bar is now the second");
    assert_eq!(
        (chord_at(&earlier, 3, 0), chord_at(&earlier, 3, 1)),
        ("C".to_string(), "G".to_string())
    );
    let gone = earlier.apply(&A::RemoveBar { bar: BarId(12) }).expect("the bar it overrides out");
    assert!(overrides(&gone).is_empty(), "its override went with it");
}
