//! The typed chart in the song's document: a record a section, bar and
//! chord, one field a fact, so two people editing one chord both land.

use chart_document::{
    Bar, BarId, ChartDocument, ChartDocumentAction, Chord, ChordId, Event, Header, Length, Marks, Push, Section, SectionId,
};
use marker::MarkId;
use project::{HistoryAction, ProjectAction, ProjectState};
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
    ours.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).expect("our step");
    assert_eq!(text_of(&ours).as_deref(), Some("VS 2\nG\nC Em\n"));
    ours.execute_all(&[ProjectAction::History(HistoryAction::Redo)]).expect("back");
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

/// Any chart put over another is undone to what it was and redone to what
/// it became: its bars in their order, with their own chords.
#[test]
fn any_change_of_the_typed_chart_is_undone_and_redone_whole() {
    let mut wrong = Vec::new();
    for seed in 1..=150u64 {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut pick = move |of: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % of as u64) as usize
        };
        let mut project = LoroProject::new(1);
        let mut now = chart();
        project
            .execute_all(&[ProjectAction::SongChart(SongChartAction::SetDocument { document: now.clone() })])
            .expect("the chart");
        for step in 0..8 {
            let was = now.clone();
            let mut did = Vec::new();
            // The numbers of what's gone are given again.
            let bars = now.sections.iter().flat_map(|section| &section.bars);
            let chords = now.chords().map(|(_, chord)| chord.id.0);
            let mut next = chords
                .chain(bars.map(|bar| bar.id.0))
                .chain(now.sections.iter().map(|section| section.id.0))
                .max()
                .unwrap_or(0);
            for _ in 0..=pick(4) {
                did.push(change(&mut now, &mut pick, &mut next));
            }
            if now == was {
                continue;
            }
            project
                .execute_all(&[ProjectAction::SongChart(SongChartAction::SetDocument { document: now.clone() })])
                .expect("a chart");
            let put = typed(&project) == now;
            project.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).expect("undone");
            let undone = typed(&project) == was;
            project.execute_all(&[ProjectAction::History(HistoryAction::Redo)]).expect("redone");
            let redone = typed(&project) == now;
            if !(put && undone && redone) {
                wrong.push(format!(
                    "{seed}.{step} {did:?}: put {put}, undone {undone}, redone {redone}\n  was {}\n  now {}\n  got {}",
                    outline(&was),
                    outline(&now),
                    outline(&typed(&project))
                ));
                break;
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of 150 charts:\n{}",
        wrong.len(),
        wrong.iter().take(6).cloned().collect::<Vec<_>>().join("\n")
    );
}

/// Each section's bars and what's in them, by number.
fn outline(chart: &ChartDocument) -> String {
    let event = |event: &Event| match event {
        Event::Chord(chord) => format!("{}{}", chord.symbol, chord.id.0),
        Event::Rest { .. } => "rest".into(),
        Event::Raw { text } => text.clone(),
    };
    let bar = |bar: &Bar| format!("{}({})", bar.id.0, bar.events.iter().map(event).collect::<Vec<_>>().join(" "));
    let section = |section: &Section| format!("{}[{}]", section.id.0, section.bars.iter().map(bar).collect::<Vec<_>>().join(" "));
    chart.sections.iter().map(section).collect::<Vec<_>>().join(" ")
}

/// One change of `chart`, as `pick` has it: what it was.
fn change(chart: &mut ChartDocument, pick: &mut impl FnMut(usize) -> usize, next: &mut u64) -> &'static str {
    let mut id = || {
        *next += 1;
        *next
    };
    let mut bar = |symbol: &str| Bar {
        id: BarId(id()),
        events: vec![Event::Chord(Chord {
            id: ChordId(id()),
            symbol: symbol.into(),
            length: Length::default(),
            push: None,
            marks: Marks::default(),
            cue: None,
        })],
        meter: None,
        before: vec![],
    };
    let at = pick(chart.sections.len());
    let bars = chart.sections[at].bars.len();
    match pick(7) {
        0 => {
            let new = Section {
                bars: vec![bar("A"), bar("B")],
                id: SectionId(id()),
                ..chart.sections[at].clone()
            };
            chart.sections.insert(pick(chart.sections.len() + 1), new);
            "section added"
        }
        1 if chart.sections.len() > 1 => {
            chart.sections.remove(at);
            "section removed"
        }
        2 if chart.sections.len() > 1 => {
            let moved = chart.sections.remove(at);
            chart.sections.insert(pick(chart.sections.len() + 1), moved);
            "section moved"
        }
        3 => {
            chart.sections[at].bars.insert(pick(bars + 1), bar("E"));
            "bar added"
        }
        4 if bars > 1 => {
            chart.sections[at].bars.remove(pick(bars));
            "bar removed"
        }
        5 if bars > 0 => {
            chart.sections[at].bars[pick(bars)].events = vec![Event::Raw { text: "r2".into() }];
            "bar's chords gone"
        }
        _ if bars > 0 => {
            let events = bar("F#m").events;
            chart.sections[at].bars[pick(bars)].events.extend(events);
            "chord added"
        }
        _ => "nothing",
    }
}

#[test]
fn the_song_key_moves_the_chart_and_bass_in_one_undo_step() {
    use item::{Item, ItemId};
    use song_key::{Key, KeyChange, SongKeyAction};
    use track::{Track, TrackId};

    let song = ProjectState::from_parts(
        [Track::new(TrackId(1), "Bass")],
        [Item::new(ItemId(1), TrackId(1), "audio", 0.0, 1.0)],
    );
    let mut copy = LoroProject::new(1);
    copy.execute_all(&song.building_actions()).unwrap();
    let text = "#C 120bpm 4/4\n\nVS 4\nC\nF\nG\nC\n";
    let chart = session_chart::edit(&song, &chart::ChartAction::SetChartText { text: text.into() }).unwrap();
    copy.execute_all(&chart).unwrap();
    let from = SongKeyAction::SetKeyChange {
        change: KeyChange {
            at: 0.,
            key: Key::major(0),
        },
    };
    copy.execute_all(&[from.into()]).unwrap();
    let before = copy.state();
    copy.execute_all(&[SongKeyAction::ChangeSongKey { root: 2, sharps: true }.into()])
        .unwrap();
    let moved = copy.state();
    assert_eq!(moved.items.get(ItemId(1)).unwrap().pitch, 2.);
    let text = session_chart::text_of(&moved, moved.chart.document.as_ref().unwrap());
    assert!(text.contains("\nD\nG\nA\nD"), "{text}");
    let midi = chart_editing::chart_text(&moved, "Test").unwrap();
    assert!(midi.contains("\nD\nG\nA\nD"), "{midi}");
    assert_eq!(moved.marks, before.marks);
    assert_eq!(moved.tempo, before.tempo);
    copy.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
    assert_eq!(copy.state(), before);
}

#[test]
fn a_song_key_supplied_in_the_batch_also_moves_legacy_chart_text() {
    use song_key::{Key, KeyChange, SongKeyAction};
    let mut copy = LoroProject::new(1);
    let text = "#C 120bpm 4/4\n\nVS 4\nC\nF\nG\nC\n";
    copy.execute_all(&[SongChartAction::SetChart { text: text.into() }.into()]).unwrap();
    copy.execute_all(&[
        SongKeyAction::SetKeyChange {
            change: KeyChange {
                at: 0.,
                key: Key::major(0),
            },
        }
        .into(),
        SongKeyAction::ChangeSongKey { root: 2, sharps: true }.into(),
    ])
    .unwrap();
    let moved = copy.state();
    assert_eq!(moved.chart.text.as_deref(), Some("#D 120bpm 4/4\n\nVS 4\nD\nG\nA\nD\n"));
    assert!(moved.chart.document.is_none());
    assert!(moved.items.all().is_empty());
}

#[test]
fn a_song_key_change_that_cannot_move_the_chart_leaves_the_song_alone() {
    use song_key::{Key, KeyChange, SongKeyAction};
    let mut copy = LoroProject::new(1);
    copy.execute_all(&[
        SongKeyAction::SetKeyChange {
            change: KeyChange {
                at: 0.,
                key: Key::major(0),
            },
        }
        .into(),
        SongChartAction::SetChart { text: "; draft".into() }.into(),
    ])
    .unwrap();
    let before = copy.state();
    let change = SongKeyAction::ChangeSongKey { root: 2, sharps: true }.into();
    assert!(copy.execute_all(&[change]).is_err());
    assert_eq!(copy.state(), before);
}
