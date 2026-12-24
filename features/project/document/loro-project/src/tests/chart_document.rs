//! The typed chart in the song's document: a record a section, bar and
//! chord, one field a fact, so two people editing one chord both land.

use chart_document::{
    Bar, BarId, ChartDocument, ChartDocumentAction, Chord, ChordId, Event, Header, Length, Marks, Push, Section, SectionId,
};
use marker::MarkId;
use project::{ProjectAction, ProjectState};
use song_chart::SongChartAction;

use crate::LoroProject;

fn chart() -> ChartDocument {
    let chord = |id, symbol: &str| {
        Event::Chord(Chord {
            id: ChordId(id),
            symbol: symbol.into(),
            length: Length::default(),
            push: None,
            marks: Marks::default(),
            cue: None,
        })
    };
    ChartDocument {
        header: Header {
            title: "Steady".into(),
            key: Some("G".into()),
            ..Header::default()
        },
        sections: vec![Section {
            id: SectionId(1),
            region: MarkId(4),
            note: None,
            key: None,
            bars: vec![
                Bar {
                    id: BarId(10),
                    events: vec![chord(100, "G")],
                    meter: None,
                    before: vec![],
                },
                Bar {
                    id: BarId(11),
                    events: vec![chord(101, "C"), chord(102, "D")],
                    meter: None,
                    before: vec!["dyn mf".into()],
                },
            ],
            after: vec![],
            link: None,
        }],
        contents: vec![],
    }
}

fn edit(edit: ChartDocumentAction) -> ProjectAction {
    ProjectAction::SongChart(SongChartAction::EditDocument { edit })
}

fn typed(copy: &LoroProject) -> ChartDocument {
    copy.state().chart.document.expect("the chart is typed")
}

/// Two copies of a song whose chart is typed.
fn two_copies() -> (LoroProject, LoroProject) {
    let mut ours = LoroProject::new(1);
    ours.execute_all(&[ProjectAction::SongChart(SongChartAction::SetDocument { document: chart() })])
        .expect("the chart");
    let mut theirs = LoroProject::new(2);
    theirs.import_all(&[ours.snapshot()]).expect("the song");
    (ours, theirs)
}

#[test]
fn the_typed_chart_is_stored_and_read_back_as_it_was() {
    let (ours, theirs) = two_copies();
    assert_eq!(typed(&ours), chart());
    assert_eq!(typed(&theirs), chart());
    assert_eq!(LoroProject::new(3).state().chart.document, None, "a song with none has none");
}

#[test]
fn one_pushing_a_chord_while_the_other_accents_it_both_land() {
    let (mut ours, mut theirs) = two_copies();
    let pushed = ours
        .execute_all(&[edit(ChartDocumentAction::SetPush {
            chord: ChordId(102),
            push: Some(Push::eighth()),
        })])
        .expect("pushed");
    let accented = theirs
        .execute_all(&[edit(ChartDocumentAction::SetMarks {
            chord: ChordId(102),
            marks: Marks {
                accent: true,
                ..Marks::default()
            },
        })])
        .expect("accented");
    ours.import_all(&[accented]).expect("their accent");
    theirs.import_all(&[pushed]).expect("our push");
    let merged = typed(&ours);
    assert_eq!(merged, typed(&theirs), "both copies the same");
    let (_, d) = merged.chords().find(|(_, chord)| chord.id == ChordId(102)).expect("the D");
    assert_eq!(
        (d.push.clone(), d.marks.accent),
        (Some(Push::eighth()), true),
        "the push and the accent both kept"
    );
}

#[test]
fn one_renaming_a_chord_while_the_other_adds_a_bar_both_land() {
    let (mut ours, mut theirs) = two_copies();
    let renamed = ours
        .execute_all(&[edit(ChartDocumentAction::SetChordSymbol {
            chord: ChordId(100),
            symbol: "Gmaj7".into(),
        })])
        .expect("renamed");
    let bar = Bar {
        id: BarId(12),
        events: vec![],
        meter: None,
        before: vec![],
    };
    let added = theirs
        .execute_all(&[edit(ChartDocumentAction::AddBar {
            section: SectionId(1),
            after: Some(BarId(11)),
            bar,
        })])
        .expect("added");
    ours.import_all(&[added]).expect("their bar");
    theirs.import_all(&[renamed]).expect("our chord");
    let merged = typed(&ours);
    assert_eq!(merged, typed(&theirs));
    assert_eq!(merged.sections[0].bars.iter().map(|bar| bar.id.0).collect::<Vec<_>>(), [10, 11, 12]);
    assert_eq!(merged.chords().next().map(|(_, chord)| chord.symbol.clone()), Some("Gmaj7".into()));
}

#[test]
fn two_people_adding_a_bar_to_one_section_both_land() {
    let (mut ours, mut theirs) = two_copies();
    let bar = |id| Bar {
        id: BarId(id),
        events: vec![],
        meter: None,
        before: vec![],
    };
    let first = ours
        .execute_all(&[edit(ChartDocumentAction::AddBar {
            section: SectionId(1),
            after: Some(BarId(10)),
            bar: bar(20),
        })])
        .expect("ours");
    let last = theirs
        .execute_all(&[edit(ChartDocumentAction::AddBar {
            section: SectionId(1),
            after: Some(BarId(11)),
            bar: bar(30),
        })])
        .expect("theirs");
    ours.import_all(&[last]).expect("their bar");
    theirs.import_all(&[first]).expect("our bar");
    let merged = typed(&ours);
    assert_eq!(merged, typed(&theirs));
    assert_eq!(
        merged.sections[0].bars.iter().map(|bar| bar.id.0).collect::<Vec<_>>(),
        [10, 20, 11, 30],
        "both bars, each where it was put"
    );
}

#[test]
fn a_cleared_chart_leaves_no_typed_chart() {
    let (mut ours, _) = two_copies();
    ours.execute_all(&[ProjectAction::SongChart(SongChartAction::ClearChart)])
        .expect("cleared");
    assert_eq!(ours.state().chart, ProjectState::default().chart);
}

#[test]
fn a_linked_chorus_and_its_own_bar_both_land_with_an_edit_to_the_content() {
    use chart_document::{ContentId, Override};
    let (mut ours, _) = two_copies();
    let second = Section {
        id: SectionId(2),
        region: MarkId(5),
        note: None,
        key: None,
        bars: vec![],
        after: vec![],
        link: None,
    };
    ours.execute_all(&[edit(ChartDocumentAction::AddSection {
        after: Some(SectionId(1)),
        section: Section {
            bars: vec![Bar {
                id: BarId(20),
                events: vec![],
                meter: None,
                before: vec![],
            }],
            ..second
        },
    })])
    .expect("a second section");
    ours.execute_all(&[edit(ChartDocumentAction::LinkSection {
        section: SectionId(2),
        to: SectionId(1),
        content: ContentId(90),
    })])
    .expect("linked");
    let mut theirs = LoroProject::new(5);
    theirs.import_all(&[ours.snapshot()]).expect("the song");
    assert_eq!(typed(&theirs), typed(&ours), "contents and links stored and read back");
    let own = Bar {
        id: BarId(40),
        events: vec![],
        meter: None,
        before: vec!["dyn f".into()],
    };
    let overridden = theirs
        .execute_all(&[edit(ChartDocumentAction::SetOverride {
            section: SectionId(2),
            bar: 0,
            with: Some(own),
        })])
        .expect("their own bar 1");
    let renamed = ours
        .execute_all(&[edit(ChartDocumentAction::SetChordSymbol {
            chord: ChordId(101),
            symbol: "Cadd9".into(),
        })])
        .expect("the content's C");
    ours.import_all(&[overridden]).expect("theirs");
    theirs.import_all(&[renamed]).expect("ours");
    let merged = typed(&ours);
    assert_eq!(merged, typed(&theirs));
    let second = merged.section(SectionId(2)).expect("the second");
    assert_eq!(
        second.link.as_ref().map(|l| l.overrides.clone()),
        Some(vec![Override {
            bar: 0,
            with: Bar {
                id: BarId(40),
                events: vec![],
                meter: None,
                before: vec!["dyn f".into()]
            }
        }])
    );
    let bars = merged.bars_of(second);
    assert!(
        bars[1].events.iter().any(|e| matches!(e, Event::Chord(c) if c.symbol == "Cadd9")),
        "the content's edit reaches the linked one"
    );
}

fn text(text: &str) -> ProjectAction {
    ProjectAction::SongChart(SongChartAction::SetChart { text: text.into() })
}

fn text_of(copy: &LoroProject) -> Option<String> {
    copy.state().chart.text
}

#[test]
fn two_people_typing_in_the_charts_text_at_once_both_land() {
    let mut ours = LoroProject::new(1);
    ours.execute_all(&[text("Song\n#G 90bpm 4/4\n\nVS 2\nG\nC\n")]).expect("the chart");
    let mut theirs = LoroProject::new(2);
    theirs.import_all(&[ours.snapshot()]).expect("the song");
    let mine = ours
        .execute_all(&[text("Song\n#G 90bpm 4/4\n\nVS 2\nG // D //\nC\n")])
        .expect("our bar");
    let yours = theirs
        .execute_all(&[text("Song\n#G 90bpm 4/4\n\nVS 2\nG\nC // Em //\n")])
        .expect("their bar");
    ours.import_all(&[yours]).expect("theirs");
    theirs.import_all(&[mine]).expect("ours");
    let both = "Song\n#G 90bpm 4/4\n\nVS 2\nG // D //\nC // Em //\n";
    assert_eq!(text_of(&ours).as_deref(), Some(both));
    assert_eq!(text_of(&theirs).as_deref(), Some(both));
}

#[test]
fn undo_takes_back_your_own_typing_and_leaves_theirs() {
    let mut ours = LoroProject::new(1);
    ours.execute_all(&[text("VS 2\nG\nC\n")]).expect("the chart");
    let mut theirs = LoroProject::new(2);
    theirs.import_all(&[ours.snapshot()]).expect("the song");
    let mine = ours.execute_all(&[text("VS 2\nG D\nC\n")]).expect("ours");
    let yours = theirs.execute_all(&[text("VS 2\nG\nC Em\n")]).expect("theirs");
    ours.import_all(&[yours]).expect("theirs");
    theirs.import_all(&[mine]).expect("ours");
    ours.execute_all(&[ProjectAction::History(project::HistoryAction::Undo)])
        .expect("our step");
    assert_eq!(text_of(&ours).as_deref(), Some("VS 2\nG\nC Em\n"));
    ours.execute_all(&[ProjectAction::History(project::HistoryAction::Redo)])
        .expect("back");
    assert_eq!(text_of(&ours).as_deref(), Some("VS 2\nG D\nC Em\n"));
}

#[test]
fn a_chart_with_no_text_reads_as_none_and_cleared_text_goes() {
    let mut copy = LoroProject::new(1);
    assert_eq!(text_of(&copy), None);
    copy.execute_all(&[text("VS 1\nG\n")]).expect("the chart");
    assert_eq!(text_of(&copy).as_deref(), Some("VS 1\nG\n"));
    copy.execute_all(&[ProjectAction::SongChart(SongChartAction::ClearChart)])
        .expect("cleared");
    assert_eq!(text_of(&copy), None);
}
