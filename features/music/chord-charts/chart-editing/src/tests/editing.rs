//! Every chart edit on a made-up song (written for these tests), each
//! checked on the page the edited chart draws.

use crate::{edit, edit_text, page, page_of};
use chart::{ChartAction, ChartPage, ChartRefusal, Push, SlotKind};
use project::{ProjectAction, ProjectState};
use tempo_map::{TempoMap, TimeSignature};

const SONG: &str = "Morning Lantern - Studio\n120bpm 4/4 #G\n\nCount 1\n\nIN 4\nG | D/F# | Em7 | Cmaj7\n\nVS 4\nG // D/F# // | Em7 | C // 'D // | G\n[lyrics lrc]\n@1 Light the lan- @2 tern @3 in the morn- @4 ing\n\nCH 4 #A\nA | E | F#m | D_2 r2\n";

fn tempo() -> TempoMap {
    TempoMap::constant(
        120.0,
        TimeSignature {
            numerator: 4,
            denominator: 4,
        },
    )
}

/// The song's text in the one form edits work on.
fn text() -> String {
    let project = song();
    crate::chart_text(&project, "Morning Lantern").expect("the song has a chart")
}

fn page_after(action: &ChartAction) -> ChartPage {
    let edited = edit_text(&text(), action).unwrap_or_else(|why| panic!("{action:?}: {why}"));
    page_of(&edited, &tempo(), "Morning Lantern").unwrap_or_else(|why| panic!("{action:?} made a chart that doesn't read: {why}\n{edited}"))
}

/// Each bar's chord line, as `C@1 D'@3 r@3`: symbol, push mark (`,` a pull's), beat.
fn line(page: &ChartPage, bar: u32) -> String {
    let bar = page.bar(bar).expect("the bar");
    let beat = bar.beat_ticks() as f64;
    bar.slots
        .iter()
        .filter_map(|slot| {
            let at = slot.at as f64 / beat + 1.0;
            match &slot.kind {
                SlotKind::Chord { symbol, pushed } => {
                    let marks = pushed.map_or(String::new(), |by| if by.is_late() { "," } else { "'" }.repeat(by.quotes()));
                    Some(format!("{symbol}{marks}@{at}"))
                }
                SlotKind::Rest => Some(format!("r@{at}")),
                SlotKind::Hold => None,
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// New ids after `from`, one per call, as a session gives them: an edit
/// can add several things (the Chart folder, its parts, their items), each
/// needing an id of its own.
fn ids(from: u64) -> impl FnMut() -> u64 {
    let mut next = from;
    move || {
        next += 1;
        next
    }
}

/// The song laid out by its chart (`chart_apply`), as a session has it.
fn song() -> ProjectState {
    let mut next = 1000;
    let mut fresh = || {
        next += 1;
        next
    };
    let applied = chart_apply::apply(SONG, "Morning Lantern", &ProjectState::default(), &mut fresh).expect("the song lays out");
    ProjectState::default().apply_all(&applied.actions).expect("the project takes it")
}

#[test]
fn the_page_has_its_sections_bars_rhythm_keys_and_words() {
    let page = page_of(&text(), &tempo(), "x").unwrap();
    assert_eq!(page.title, "Morning Lantern");
    assert_eq!(page.count_in, 1);
    assert_eq!(
        page.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["Intro", "Verse", "Chorus"]
    );
    assert_eq!(line(&page, 5), "G@1 D/F#@3");
    assert_eq!(line(&page, 7), "C@1 D'@3", "a push marked where it's written");
    assert_eq!(line(&page, 12), "D@1 r@3", "a rest");
    assert_eq!(
        page.bar(9).and_then(|bar| bar.key.clone()).as_deref(),
        Some("A"),
        "the chorus is in A"
    );
    assert_eq!(page.bar(1).and_then(|bar| bar.key.clone()), None, "the opening key isn't a change");
    assert_eq!(page.bar(5).and_then(|bar| bar.lyric.clone()).as_deref(), Some("Light the lan-"));
    assert_eq!(page.bar(7).and_then(|bar| bar.lyric.clone()).as_deref(), Some("in the morn-"));
    // Bar 1 plays after the bar counted in: 2 to 4 s at 120.
    assert_eq!(page.bar(1).map(|bar| bar.plays.clone()), Some(vec![(2.0, 4.0)]));
    assert_eq!(page.playing(9.0).map(|bar| bar.number), Some(4));
}

#[test]
fn a_chord_typed_on_a_beat_takes_it_to_the_next_chord() {
    let page = page_after(&ChartAction::SetChord {
        bar: 6,
        beat: 3,
        chord: "Am7".into(),
    });
    assert_eq!(line(&page, 6), "Em7@1 Am7@3");
    let page = page_after(&ChartAction::SetChord {
        bar: 5,
        beat: 1,
        chord: "Gsus4".into(),
    });
    assert_eq!(line(&page, 5), "Gsus4@1 D/F#@3", "the chord after stays");
    // Spelt as typed: D# stays D#, not Eb.
    let page = page_after(&ChartAction::SetChord {
        bar: 2,
        beat: 1,
        chord: "D#m".into(),
    });
    assert_eq!(line(&page, 2), "D#m@1");
}

#[test]
fn a_rest_and_a_push_go_on_beats() {
    let page = page_after(&ChartAction::SetRest { bar: 6, beat: 3 });
    assert_eq!(line(&page, 6), "Em7@1 r@3");
    let page = page_after(&ChartAction::SetPush {
        bar: 7,
        beat: 3,
        pushed: false,
        by: Push::Eighth,
    });
    assert_eq!(line(&page, 7), "C@1 D@3", "on its beat");
    let page = page_after(&ChartAction::SetPush {
        bar: 5,
        beat: 3,
        pushed: true,
        by: Push::Eighth,
    });
    assert_eq!(line(&page, 5), "G@1 D/F#'@3");
    assert_eq!(
        edit_text(
            &text(),
            &ChartAction::SetPush {
                bar: 5,
                beat: 2,
                pushed: true,
                by: Push::Eighth
            }
        ),
        Err(ChartRefusal::NoChordThere { bar: 5, beat: 2 })
    );
    let page = page_after(&ChartAction::SetPush {
        bar: 5,
        beat: 3,
        pushed: true,
        by: Push::Sixteenth,
    });
    assert_eq!(line(&page, 5), "G@1 D/F#''@3");
    let page = page_after(&ChartAction::SetPush {
        bar: 7,
        beat: 3,
        pushed: true,
        by: Push::Sixteenth,
    });
    assert_eq!(line(&page, 7), "C@1 D''@3", "a sixteenth in the eighth's place");
}

#[test]
fn a_downbeat_is_pushed_over_the_barline_and_back() {
    let song = "Lantern Pushes\n120bpm 4/4 #G\n\nVS 4\nG // D // | C | C // r2 | Em // D //\n\nCH 2\nC | G\n";
    let page = |text: &str| page_of(text, &tempo(), "Lantern Pushes").expect("it reads");
    let lines = |text: &str| (1..=6).map(|bar| line(&page(text), bar)).collect::<Vec<_>>();
    for (by, mark) in [(Push::Eighth, "'"), (Push::Sixteenth, "''")] {
        // After a chord, after a rest, a section's first bar, the chart's first.
        for bar in [2, 4, 5, 1] {
            let push = |pushed| ChartAction::SetPush { bar, beat: 1, pushed, by };
            let early = edit_text(song, &push(true)).unwrap_or_else(|why| panic!("bar {bar} {by:?}: {why}"));
            let mut wanted = lines(song);
            let at = bar as usize - 1;
            wanted[at] = wanted[at].replacen("@1", &format!("{mark}@1"), 1);
            assert_eq!(lines(&early), wanted, "bar {bar} {by:?}: {early}");
            let back = edit_text(&early, &push(false)).unwrap_or_else(|why| panic!("bar {bar} {by:?} back: {why}"));
            assert_eq!(lines(&back), lines(song), "bar {bar} {by:?} back: {back}");
        }
    }
    // The bar before is still its own to edit, its neighbour's push kept.
    let early = edit_text(
        song,
        &ChartAction::SetPush {
            bar: 2,
            beat: 1,
            pushed: true,
            by: Push::Eighth,
        },
    )
    .expect("pushed");
    let edited = edit_text(
        &early,
        &ChartAction::SetChord {
            bar: 1,
            beat: 3,
            chord: "Bm".into(),
        },
    )
    .expect("bar 1 takes a chord");
    assert_eq!(
        (line(&page(&edited), 1), line(&page(&edited), 2)),
        ("G@1 Bm@3".into(), "C'@1".into()),
        "{edited}"
    );
}

#[test]
fn a_chord_is_pulled_changed_and_put_back_wherever_it_is_written() {
    let page = |text: &str| page_of(text, &tempo(), "Lantern Pulls").expect("it reads");
    for song in [
        "Lantern Pulls\n120bpm 4/4 #G\n\nVS 3\nG // D // | C | C // r2\n\nCH 2\nC | G\n",
        "Lantern Pulls\n120bpm 4/4 #G\n\nVS 3\nG_2 D_2 | C | C_2 r2\n\nCH 2\nC | G\n",
    ] {
        let lines = |text: &str| (1..=5).map(|bar| line(&page(text), bar)).collect::<Vec<_>>();
        // Within a bar, its first chord, before a rest, a section's first, the chart's first and last.
        for (bar, beat) in [(1, 3), (2, 1), (3, 1), (4, 1), (1, 1), (5, 1)] {
            let mut text = song.to_owned();
            for (pushed, by, mark) in [
                (true, Push::LateEighth, ","),
                (true, Push::LateSixteenth, ",,"),
                (true, Push::Eighth, "'"),
                (true, Push::LateEighth, ","),
                (false, Push::LateEighth, ""),
            ] {
                let action = ChartAction::SetPush { bar, beat, pushed, by };
                text = edit_text(&text, &action).unwrap_or_else(|why| panic!("{action:?}: {why}\n{text}"));
                let mut wanted = lines(song);
                let at = bar as usize - 1;
                wanted[at] = wanted[at].replacen(&format!("@{beat}"), &format!("{mark}@{beat}"), 1);
                assert_eq!(lines(&text), wanted, "{action:?}: {text}");
            }
        }
    }
}

#[test]
fn an_accented_chord_is_pushed_once_and_keeps_its_accent() {
    let text = "Song\n120bpm 4/4 #C\n\nVS 1\n| C // >G // |\n";
    let pushed = edit_text(
        text,
        &ChartAction::SetPush {
            bar: 1,
            beat: 3,
            pushed: true,
            by: Push::Eighth,
        },
    )
    .expect("pushed");
    assert!(pushed.contains(">'G"), "{pushed}");
    let sooner = edit_text(
        &pushed,
        &ChartAction::SetPush {
            bar: 1,
            beat: 3,
            pushed: true,
            by: Push::Sixteenth,
        },
    )
    .expect("pushed");
    assert!(sooner.contains(">''G"), "{sooner}");
    let back = edit_text(
        &sooner,
        &ChartAction::SetPush {
            bar: 1,
            beat: 3,
            pushed: false,
            by: Push::Sixteenth,
        },
    )
    .expect("on its beat");
    assert!(back.contains(">G") && !back.contains('\''), "{back}");
}

#[test]
fn a_bar_added_or_removed_moves_the_bars_and_words_after_it() {
    let page = page_after(&ChartAction::AddBar { after: 5 });
    assert_eq!(page.sections[1].bars.len(), 5, "the verse has a bar more");
    assert_eq!(line(&page, 6), "r@1", "empty until a chord is typed");
    assert_eq!(line(&page, 7), "Em7@1");
    assert_eq!(
        page.bar(7).and_then(|bar| bar.lyric.clone()).as_deref(),
        Some("tern"),
        "its words moved with it"
    );
    let page = page_after(&ChartAction::RemoveBar { bar: 6 });
    assert_eq!(page.sections[1].bars.len(), 3);
    assert_eq!(line(&page, 6), "C@1 D'@3");
    assert_eq!(page.bar(6).and_then(|bar| bar.lyric.clone()).as_deref(), Some("in the morn-"));
    let page = page_after(&ChartAction::AddBar { after: 0 });
    assert_eq!(line(&page, 1), "r@1", "a bar before the first");
}

#[test]
fn sections_are_named_and_moved() {
    let page = page_after(&ChartAction::NameSection {
        section: 3,
        name: "Tag".into(),
    });
    assert_eq!(page.sections[2].name, "Tag");
    assert_eq!(page.bar(9).and_then(|bar| bar.key.clone()).as_deref(), Some("A"), "its key kept");
    let page = page_after(&ChartAction::NameSection {
        section: 1,
        name: "Verse".into(),
    });
    // Two verses back to back: the chart calls them a and b.
    assert_eq!(
        page.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["Verse a", "Verse b", "Chorus"],
        "a verse is named as one"
    );
    let page = page_after(&ChartAction::MoveSection { section: 3, to: 1 });
    assert_eq!(
        page.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["Chorus", "Intro", "Verse"]
    );
    assert_eq!(line(&page, 1), "A@1");
    let page = page_after(&ChartAction::MoveSection { section: 1, to: 3 });
    assert_eq!(
        page.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["Verse", "Chorus", "Intro"]
    );
}

#[test]
fn a_key_change_and_a_lyric_line_go_on_bars() {
    let page = page_after(&ChartAction::SetKey { bar: 11, key: "Bb".into() });
    assert_eq!(page.bar(11).and_then(|bar| bar.key.clone()).as_deref(), Some("Bb"));
    let page = page_after(&ChartAction::SetKey { bar: 5, key: "Em".into() });
    assert_eq!(
        page.bar(5).and_then(|bar| bar.key.clone()).as_deref(),
        Some("Em"),
        "a section's first bar: on its header"
    );
    let page = page_after(&ChartAction::SetLyric {
        bar: 10,
        words: "Raise it high".into(),
    });
    assert_eq!(
        page.bar(10).and_then(|bar| bar.lyric.clone()).as_deref(),
        Some("Raise it high"),
        "a lane made for the chorus"
    );
    let page = page_after(&ChartAction::SetLyric {
        bar: 6,
        words: "tern a-".into(),
    });
    assert_eq!(page.bar(6).and_then(|bar| bar.lyric.clone()).as_deref(), Some("tern a-"));
    assert_eq!(
        page.bar(5).and_then(|bar| bar.lyric.clone()).as_deref(),
        Some("Light the lan-"),
        "the others kept"
    );
    let page = page_after(&ChartAction::SetLyric {
        bar: 6,
        words: String::new(),
    });
    assert_eq!(page.bar(6).and_then(|bar| bar.lyric.clone()), None);
}

#[test]
fn an_edit_is_the_chart_items_midi_written_in_place_one_step() {
    let project = song();
    assert!(project.chart.text.is_some(), "laid out from a written chart");
    let item = crate::chart_item(&project).expect("a chart item").id;
    let mut fresh = ids(5000);
    let actions = edit(
        &project,
        "Morning Lantern",
        &ChartAction::SetChord {
            bar: 6,
            beat: 1,
            chord: "Bm7".into(),
        },
        &mut fresh,
    )
    .expect("done");
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, ProjectAction::Item(item::ItemAction::SetItemData { id, .. }) if *id == item)),
        "{actions:?}"
    );
    assert!(
        !actions.iter().any(|a| matches!(
            a,
            ProjectAction::Item(item::ItemAction::AddItem { .. } | item::ItemAction::RemoveItem { .. })
        )),
        "in place"
    );
    let after = project.apply_all(&actions).expect("the project takes it");
    assert_eq!(after.chart.text, None, "from now on the MIDI is the chart");
    assert_eq!(line(&page(&after, "Morning Lantern"), 6), "Bm7@1");
    // And the chord band reads the same chart.
    let bar6 = page(&after, "Morning Lantern").bar(6).map(|bar| bar.plays[0].0).unwrap();
    let chords = chart_reader::chords_written(
        &after.chart,
        crate::chart_item(&after).and_then(midi_item::MidiItem::of).as_ref(),
        Some(&after.tempo),
    );
    assert!(
        chords.iter().any(|c| c.name == "Bm7" && (c.start - bar6).abs() < 1e-6),
        "{chords:?}"
    );
    // A bar added lays the song out again: the chorus region moves on a bar.
    let added = edit(&after, "Morning Lantern", &ChartAction::AddBar { after: 8 }, &mut fresh).expect("done");
    assert!(
        added.iter().any(|a| matches!(a, ProjectAction::Marker(_))),
        "the sections follow: {added:?}"
    );
    assert_eq!(
        edit(&ProjectState::default(), "x", &ChartAction::AddBar { after: 0 }, &mut fresh),
        Err(ChartRefusal::NoChart)
    );
}

#[test]
fn a_chord_edit_leaves_the_songs_own_tempo_map_and_a_first_chart_is_its_item() {
    // A song with its own tempo point and no chart.
    let song = ProjectState::default()
        .apply_all(&[ProjectAction::Tempo(tempo_map::TempoAction::AddTempoPoint {
            point: tempo_map::TempoPoint::new(4.0, 132.0),
        })])
        .unwrap();
    let mut next = 10;
    let mut fresh = || {
        next += 1;
        next
    };
    let text = "Song - Studio\n120bpm 4/4 #Eb\n\nVS 4\nEb | Cm | Ab | Bb\n";
    let begun = crate::begin(&song, "Song", text, &mut fresh).expect("a chart");
    assert!(
        !begun
            .iter()
            .any(|a| matches!(a, ProjectAction::Tempo(_) | ProjectAction::SongChart(_) | ProjectAction::Marker(_))),
        "only its item: {begun:?}"
    );
    let charted = song.apply_all(&begun).unwrap();
    assert!(crate::chart_item(&charted).is_some());
    assert_eq!(charted.chart.text, None);
    let edited = edit(
        &charted,
        "Song",
        &ChartAction::SetChord {
            bar: 2,
            beat: 1,
            chord: "Cm7".into(),
        },
        &mut fresh,
    )
    .expect("done");
    let after = charted.apply_all(&edited).unwrap();
    assert_eq!(after.tempo, song.tempo, "the song's tempo point kept");
    assert_eq!(line(&page(&after, "Song"), 2), "Cm7@1");
}

/// A chart edit needs no stored state of its own: it comes to the
/// project's own actions (the chart item's data, its sections, its key), so
/// the `.session` text and the stored document already carry it.
#[test]
fn an_edited_chart_survives_the_session_text_and_the_stored_document() {
    let mut fresh = ids(7000);
    let before = song();
    let actions = edit(
        &before,
        "Morning Lantern",
        &ChartAction::SetChord {
            bar: 6,
            beat: 3,
            chord: "Am7".into(),
        },
        &mut fresh,
    )
    .expect("done");
    let after = before.apply_all(&actions).unwrap();
    let edited = page(&after, "Morning Lantern");
    assert_eq!(line(&edited, 6), "Em7@1 Am7@3");
    // Written as a .session and read back.
    let text = session_text::to_text(&after);
    let read = session_text::from_text(&text).expect("the session reads");
    assert_eq!(page(&read, "Morning Lantern"), edited, "the .session text carries it");
    // Stored as the document (Loro), the song first, then the edit.
    let mut stored = loro_project::LoroProject::new(1);
    let laid = ProjectState::default();
    let mut next = 1000;
    let mut fresh_song = || {
        next += 1;
        next
    };
    let applied = chart_apply::apply(SONG, "Morning Lantern", &laid, &mut fresh_song).unwrap();
    stored.execute_all(&applied.actions).expect("the song stored");
    stored.execute_all(&actions).expect("the edit stored");
    assert_eq!(page(&stored.state(), "Morning Lantern"), edited, "the stored document carries it");
}

#[test]
fn a_whole_text_is_the_chart_items_midi_written_in_place_one_step() {
    let project = song();
    let item = crate::chart_item(&project).expect("a chart item").id;
    let typed = text().replace("Em7_1\n", "Bm7_1\n");
    let mut fresh = ids(5000);
    let actions = edit(&project, "Morning Lantern", &ChartAction::SetChartText { text: typed }, &mut fresh).expect("it reads");
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, ProjectAction::Item(item::ItemAction::SetItemData { id, .. }) if *id == item)),
        "{actions:?}"
    );
    assert!(
        !actions.iter().any(|a| matches!(
            a,
            ProjectAction::Item(item::ItemAction::AddItem { .. } | item::ItemAction::RemoveItem { .. })
        )),
        "in place"
    );
    let after = project.apply_all(&actions).expect("the project takes it");
    assert_eq!(after.chart.text, None, "the MIDI is the chart");
    assert_eq!(
        line(&page(&after, "Morning Lantern"), 6),
        "Bm7@1",
        "what was typed is what the page shows"
    );
    assert_eq!(line(&page(&after, "Morning Lantern"), 3), "Bm7@1");
}

#[test]
fn a_song_with_no_chart_gets_one_from_a_whole_text() {
    let mut fresh = {
        let mut next = 0;
        move || {
            next += 1;
            next
        }
    };
    let typed = "Fresh Start\n100bpm 3/4 #D\n\nVS 2\nD // G /\nA\n".to_owned();
    let actions = edit(
        &ProjectState::default(),
        "x",
        &ChartAction::SetChartText { text: typed },
        &mut fresh,
    )
    .expect("it reads");
    let after = ProjectState::default().apply_all(&actions).expect("the project takes it");
    assert!(crate::chart_item(&after).is_some(), "a chart item");
    let page = page(&after, "x");
    assert_eq!(page.meter, (3, 4));
    assert_eq!(line(&page, 1), "D@1 G@3");
    assert_eq!(line(&page, 2), "A@1");
}

#[test]
fn a_whole_text_that_does_not_read_is_refused_where_it_stops_reading() {
    let mut fresh = ids(5000);
    let project = song();
    let typed = "Broken\n120bpm 4/4\n\nVS 1\nG\nC\n".to_owned();
    let refused =
        edit(&project, "x", &ChartAction::SetChartText { text: typed.clone() }, &mut fresh).expect_err("one bar said, two written");
    let ChartRefusal::DoesNotRead { line, why, .. } = &refused else {
        panic!("{refused:?}")
    };
    assert_eq!(*line, 4, "at the verse, where it stops reading: {refused}");
    assert!(!why.is_empty());
    assert_eq!(
        edit_text(&text(), &ChartAction::SetChartText { text: typed }),
        Err(refused),
        "the same refusal from the text alone"
    );
    assert_eq!(crate::reads(&text()), Ok(()));
}

#[test]
fn the_text_mode_gets_back_what_was_typed_until_the_chart_is_changed_another_way() {
    let mut fresh = ids(5000);
    let project = song();
    let typed = "Morning Lantern - Studio\n120bpm 4/4 #G\n\nCount 1\n\nIN 4\nG | D/F# | Em7 | Cmaj7 ; four bars a line\n\nVS 4\nG // D/F# // | Bm7 | C // 'D // | G\n\nCH 4 #A\nA | E | F#m | D_2 r2\n".to_owned();
    let actions = edit(&project, "x", &ChartAction::SetChartText { text: typed.clone() }, &mut fresh).expect("it reads");
    let after = project.apply_all(&actions).expect("taken");
    assert_eq!(
        crate::chart_source(&after, "x").as_deref(),
        Some(typed.as_str()),
        "its lines and comment kept"
    );
    let chord = edit(
        &after,
        "x",
        &ChartAction::SetChord {
            bar: 6,
            beat: 1,
            chord: "Am7".into(),
        },
        &mut fresh,
    )
    .expect("done");
    let edited = after.apply_all(&chord).expect("taken");
    let source = crate::chart_source(&edited, "x").expect("a chart");
    assert!(source.contains("Am7"), "the edit is in the text:\n{source}");
    assert_eq!(
        source,
        crate::chart_text(&edited, "x").expect("a chart"),
        "the MIDI's text, until #946 patches the source in place"
    );
}

/// A song with no chart item and no written chart, only its regions and
/// markers (a recital song played to a click), still has its chart: the
/// structure chart of its sections, under its own title, its cues in it,
/// and the page reads it (the chart view's stage desk draws it).
#[test]
fn a_song_with_only_regions_and_markers_has_a_structure_chart() {
    use marker::{MarkId, Marker, MarkerAction, Region};
    let regions = [
        (1, 0.0, 8.0, "Intro"),
        (2, 8.0, 24.0, "Verse 1"),
        (3, 24.0, 32.0, "Breakdown - Dropped"),
    ];
    let mut actions: Vec<ProjectAction> = regions
        .iter()
        .map(|(id, start, end, name)| {
            ProjectAction::Marker(MarkerAction::AddRegion {
                region: Region::new(MarkId(*id), *start, *end, *name),
            })
        })
        .collect();
    actions.push(ProjectAction::Marker(MarkerAction::AddMarker {
        marker: Marker::new(MarkId(10), 9.0, "stop"),
    }));
    actions.push(ProjectAction::Marker(MarkerAction::AddMarker {
        marker: Marker::new(MarkId(11), 9.0, "kick"),
    }));
    let project = ProjectState::default().apply_all(&actions).expect("a song of regions");
    let text = crate::chart_text(&project, "Out Of The Black").expect("a chart from its regions");
    assert!(text.contains("Out Of The Black"), "its title: {text}");
    assert!(text.contains("\"Stop 3\""), "its stop: {text}");
    assert!(!text.contains("kick"), "a drum hit found is no cue: {text}");
    let page = page(&project, "Out Of The Black");
    assert_eq!(
        page.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["Intro", "Verse", "Breakdown - Dropped"]
    );
    assert_eq!(page.bars().count(), 16, "4 + 8 + 4 bars");
}

/// A made-up chart with bars alone on their lines and bars sharing one.
const MARKED: &str = "Lantern Marks - Studio\n#G 100bpm 4/4\n\nVS 6\nG\nC\nEm | D | C | G\n";

fn marked(text: &str, bar: u32, mark: chart::BarMark, on: bool) -> String {
    edit_text(
        text,
        &ChartAction::SetBarMark {
            bar,
            mark: mark.clone(),
            on,
        },
    )
    .unwrap_or_else(|why| panic!("{mark:?} on bar {bar}: {why}\n{text}"))
}

#[test]
fn every_road_sign_a_palette_writes_is_one_the_chart_follows() {
    for sign in chart::Navigation::ALL {
        assert!(chord_chart::chart::RoadSign::read(sign.words()).is_some(), "{sign:?}");
    }
}

#[test]
fn a_feel_goes_over_its_bar_beside_a_road_sign_and_comes_off() {
    use chart::{BarMark, Feel, Navigation};
    for feel in Feel::ALL {
        assert!(chord_chart::chart::Feel::read(feel.words()).is_some(), "{feel:?}");
    }
    let swing = marked(MARKED, 3, BarMark::Feel { feel: Feel::Swing }, true);
    assert!(swing.contains("^\"Swing\" Em"), "{swing}");
    let signed = marked(&swing, 3, BarMark::Navigation { sign: Navigation::Segno }, true);
    let straight = marked(&signed, 3, BarMark::Feel { feel: Feel::Straight }, true);
    assert_eq!(
        crate::bar_marks(&straight, 3)
            .into_iter()
            .filter(|mark| matches!(mark, BarMark::Feel { .. }))
            .collect::<Vec<_>>(),
        [BarMark::Feel { feel: Feel::Straight }],
        "one feel a bar"
    );
    assert!(straight.contains("Segno"), "{straight}");
    let off = marked(&swing, 3, BarMark::Feel { feel: Feel::Swing }, false);
    assert_eq!(off, MARKED);
}

#[test]
fn a_bar_is_the_one_before_it_again_or_written_out() {
    use chart::BarMark;
    let sign = marked(MARKED, 5, BarMark::RepeatBar, true);
    assert!(sign.contains("\nEm | D | % | G\n"), "{sign}");
    assert_eq!(crate::bar_marks(&sign, 5), [BarMark::RepeatBar]);
    // Its own marks stay, and so does the bar's line.
    let tempo = marked(&marked(MARKED, 2, BarMark::Tempo { bpm: 132 }, true), 2, BarMark::RepeatBar, true);
    assert!(tempo.contains("\n->132 %\n"), "{tempo}");
    assert!(marked(&tempo, 2, BarMark::RepeatBar, false).contains("\n->132 G\n"));
    // Written out, a sign after a sign is the bar they both repeat.
    let two = marked(&sign, 6, BarMark::RepeatBar, true);
    assert!(marked(&two, 6, BarMark::RepeatBar, false).contains("\nEm | D | % | D\n"));
    let three = "Lantern Marks - Studio\n#G 100bpm 4/4\n\nVS 4\nG %3\n";
    assert!(
        marked(three, 3, BarMark::RepeatBar, false).contains("\nG % | G | %\n"),
        "{}",
        marked(three, 3, BarMark::RepeatBar, false)
    );
    // Nothing before it, or notes of its own: refused, and nothing changes.
    let notes = "Lantern Marks - Studio\n#G 100bpm 4/4\n\nVS 2\nG\n<< C ; m{ C:51 } >>\n";
    for (text, bar) in [(MARKED, 1), (notes, 2)] {
        assert!(
            edit_text(
                text,
                &ChartAction::SetBarMark {
                    bar,
                    mark: BarMark::RepeatBar,
                    on: true
                }
            )
            .is_err()
        );
    }
}

#[test]
fn a_mark_in_a_bars_text_is_written_before_its_chords_and_replaced_or_taken_off() {
    use chart::{BarMark, Navigation};
    let tempo = marked(MARKED, 2, BarMark::Tempo { bpm: 132 }, true);
    assert!(tempo.contains("\n->132 C\n"), "{tempo}");
    // 6/8 is counted in dotted quarters, and its mark says so.
    let six = marked(&MARKED.replace("4/4", "6/8"), 2, BarMark::Tempo { bpm: 72 }, true);
    assert!(six.contains("\n->4.=72 C\n"), "{six}");
    assert_eq!(crate::bar_marks(&tempo, 2), [BarMark::Tempo { bpm: 132 }]);
    let again = marked(&tempo, 2, BarMark::Tempo { bpm: 90 }, true);
    assert!(again.contains("\n->90 C\n") && !again.contains("132"), "one tempo a bar: {again}");
    let meter = marked(
        &again,
        2,
        BarMark::Meter {
            numerator: 3,
            denominator: 4,
            once: true,
        },
        true,
    );
    assert!(meter.contains("\n!T3/4 ->90 C\n"), "{meter}");
    let sign = marked(
        &meter,
        4,
        BarMark::Navigation {
            sign: Navigation::DalSegnoAlCoda,
        },
        true,
    );
    assert!(sign.contains("| ^\"D.S. al Coda\" D |"), "a bar sharing its line: {sign}");
    assert_eq!(
        crate::bar_marks(&sign, 4),
        [BarMark::Navigation {
            sign: Navigation::DalSegnoAlCoda
        }]
    );
    let off = marked(&sign, 2, BarMark::Tempo { bpm: 0 }, false);
    assert!(off.contains("\n!T3/4 C\n"), "off is off whatever the number: {off}");
    let off = marked(
        &off,
        2,
        BarMark::Meter {
            numerator: 3,
            denominator: 4,
            once: true,
        },
        false,
    );
    let off = marked(&off, 4, BarMark::Navigation { sign: Navigation::Segno }, false);
    assert_eq!(off, MARKED, "every mark taken off: the text as it was");
}

#[test]
fn a_repeat_is_its_signs_around_the_bars_and_an_ending_is_in_its_bar() {
    use chart::BarMark;
    let open = marked(MARKED, 3, BarMark::RepeatStart, true);
    let closed = marked(&open, 4, BarMark::RepeatEnd { times: 3 }, true);
    let ending = marked(&closed, 4, BarMark::Ending { number: 1 }, true);
    let second = marked(&ending, 5, BarMark::Ending { number: 2 }, true);
    assert!(second.contains("\n|: Em | [1] D :|x3 [2] C | G\n"), "{second}");
    let page = page_of(&second, &tempo(), "Lantern Marks").expect("it reads");
    assert_eq!(page.bars().count(), 6, "the signs are barlines, not bars");
    assert_eq!(crate::bar_marks(&second, 3), [BarMark::RepeatStart]);
    assert_eq!(
        crate::bar_marks(&second, 4),
        [BarMark::Ending { number: 1 }, BarMark::RepeatEnd { times: 3 }]
    );
    let twice = marked(&second, 4, BarMark::RepeatEnd { times: 2 }, true);
    assert!(twice.contains("[1] D :| [2] C"), "played twice is the bare sign: {twice}");
    let none = marked(
        &marked(&twice, 4, BarMark::RepeatEnd { times: 2 }, false),
        3,
        BarMark::RepeatStart,
        false,
    );
    assert!(none.contains("\nEm | [1] D | [2] C | G\n"), "the plain barlines back: {none}");
}

#[test]
fn a_repeat_round_bars_written_without_barlines_keeps_them_bars() {
    use chart::BarMark;
    let song = "Lantern Marks - Studio\n#F 92bpm 4/4\n\nVS 4\nF Dm Gm C7\n\nCH 4\nBb C F F\n";
    let chords = |text: &str| {
        let page = page_of(text, &tempo(), "Lantern Marks").expect("it reads");
        page.bars().map(|bar| format!("{:?}", bar.slots)).collect::<Vec<_>>()
    };
    let open = marked(song, 5, BarMark::RepeatStart, true);
    assert!(open.contains("\n|: Bb //// | C //// | F //// | F ////\n"), "{open}");
    let closed = marked(&open, 8, BarMark::RepeatEnd { times: 2 }, true);
    assert!(closed.contains("\n|: Bb //// | C //// | F //// | F //// :|\n"), "{closed}");
    assert_eq!(chords(&closed), chords(song), "each bar has the chords it had");
    let end = marked(song, 4, BarMark::RepeatEnd { times: 2 }, true);
    assert!(end.contains("\nF //// | Dm //// | Gm //// | C7 //// :|\n"), "{end}");
    let within = marked(
        &marked(song, 6, BarMark::RepeatStart, true),
        7,
        BarMark::RepeatEnd { times: 2 },
        true,
    );
    assert!(within.contains("\nBb //// |: C //// | F //// :| F ////\n"), "{within}");
    assert_eq!(chords(&within), chords(song));
}

#[test]
fn a_dynamic_is_a_line_before_its_bar_which_gets_a_line_of_its_own() {
    use chart::BarMark;
    let loud = |level: &str| BarMark::Dynamic {
        level: level.to_owned(),
        beat: 1,
    };
    let first = marked(MARKED, 2, loud("mf"), true);
    assert!(first.contains("G\ndyn mf\nC\n"), "{first}");
    let replaced = marked(&first, 2, loud("ff"), true);
    assert!(
        replaced.contains("G\ndyn ff\nC\n") && !replaced.contains("mf"),
        "one dynamic a bar: {replaced}"
    );
    let shared = marked(&replaced, 5, loud("p"), true);
    assert!(
        shared.contains("Em | D\ndyn p\nC | G\n"),
        "a bar sharing its line gets one of its own: {shared}"
    );
    assert_eq!(crate::bar_marks(&shared, 5), [loud("p")]);
    let page = page_of(&shared, &tempo(), "Lantern Marks").expect("it reads");
    assert_eq!(page.bars().count(), 6, "the bars are the bars they were");
    let off = marked(&shared, 2, loud("ff"), false);
    assert!(off.contains("G\nC\n"), "{off}");
}

#[test]
fn a_dynamic_is_on_its_beat_and_a_bar_has_one_a_beat() {
    use chart::BarMark;
    let on = |level: &str, beat| BarMark::Dynamic {
        level: level.to_owned(),
        beat,
    };
    let both = marked(&marked(MARKED, 2, on("p", 1), true), 2, on("f", 3), true);
    assert!(both.contains("\ndyn p\ndyn f@3\nC\n"), "{both}");
    assert_eq!(crate::bar_marks(&both, 2), [on("p", 1), on("f", 3)]);
    let louder = marked(&both, 2, on("ff", 3), true);
    assert_eq!(crate::bar_marks(&louder, 2), [on("p", 1), on("ff", 3)], "beat 1's stays: {louder}");
    assert_eq!(crate::bar_marks(&marked(&louder, 2, on("p", 1), false), 2), [on("ff", 3)]);
    let past = edit_text(
        MARKED,
        &ChartAction::SetBarMark {
            bar: 2,
            mark: on("f", 5),
            on: true,
        },
    );
    assert_eq!(past, Err(ChartRefusal::NoSuchBeat { bar: 2, beat: 5 }));
}

#[test]
fn a_hairpin_runs_over_its_bars_beside_a_dynamic_and_a_cue() {
    use chart::{BarMark, Swell};
    let hairpin = |swell, bars| BarMark::Hairpin {
        swell,
        bars,
        beat: 1,
        until: 0,
    };
    let louder = marked(MARKED, 1, hairpin(Swell::Crescendo, 2), true);
    assert!(louder.contains("\nhairpin < 1..+1\nG\n"), "{louder}");
    assert_eq!(crate::bar_marks(&louder, 1), [hairpin(Swell::Crescendo, 2)]);
    assert_eq!(crate::bar_marks(&louder, 2), [], "it's the first bar's");
    // Another takes its place; a dynamic and an instrument's cue stay.
    let cued = edit_text(
        &louder,
        &ChartAction::SetCue {
            bar: 1,
            cue: "@drums Build".into(),
        },
    )
    .unwrap();
    let marks = marked(
        &marked(
            &cued,
            1,
            BarMark::Dynamic {
                level: "p".into(),
                beat: 1,
            },
            true,
        ),
        1,
        hairpin(Swell::Diminuendo, 1),
        true,
    );
    assert!(marks.contains("\n@drums \"Build\"\ndyn p\nhairpin > 1..+0\nG\n"), "{marks}");
    assert_eq!(
        crate::bar_marks(&marks, 1),
        [
            BarMark::Dynamic {
                level: "p".into(),
                beat: 1
            },
            hairpin(Swell::Diminuendo, 1)
        ]
    );
    let again = edit_text(
        &marks,
        &ChartAction::SetCue {
            bar: 1,
            cue: "@drums Down".into(),
        },
    )
    .unwrap();
    assert!(
        again.contains("@drums \"Down\"\ndyn p\n") && !again.contains("Build"),
        "one cue, over the dynamic: {again}"
    );
    let off = marked(&marks, 1, hairpin(Swell::Diminuendo, 1), false);
    assert!(off.contains("\ndyn p\nG\n") && !off.contains("hairpin"), "{off}");
    // Over beats of a bar, one after another, each its own.
    let beats = |swell, beat, until| BarMark::Hairpin {
        swell,
        bars: 1,
        beat,
        until,
    };
    let both = marked(
        &marked(MARKED, 1, beats(Swell::Crescendo, 1, 2), true),
        1,
        beats(Swell::Diminuendo, 3, 4),
        true,
    );
    assert!(both.contains("\nhairpin < 1..+0:2\nhairpin > 3..+0\nG\n"), "{both}");
    assert_eq!(
        crate::bar_marks(&both, 1),
        [beats(Swell::Crescendo, 1, 2), beats(Swell::Diminuendo, 3, 0)]
    );
    let one = marked(&both, 1, beats(Swell::Crescendo, 1, 2), false);
    assert!(!one.contains("hairpin <") && one.contains("hairpin > 3..+0"), "{one}");
    let past = edit_text(
        MARKED,
        &ChartAction::SetBarMark {
            bar: 2,
            mark: hairpin(Swell::Crescendo, 40),
            on: true,
        },
    );
    assert!(
        matches!(past, Err(ChartRefusal::CannotEdit { bar: 2, .. })),
        "past its section's end: {past:?}"
    );
}

/// An edit of `text`, its bars from the first section on.
fn edited(text: &str, action: &ChartAction) -> Result<String, String> {
    let head = text.find("\n\n").expect("a header") + 2;
    let out = edit_text(text, action).map_err(|why| why.to_string())?;
    page_of(&out, &tempo(), "S").map_err(|why| format!("{why}\n{out}"))?;
    Ok(out[head.min(out.len())..].to_owned())
}

#[test]
fn an_edit_on_a_line_played_twice_changes_its_own_bar_only() {
    use chart::BarMark;
    let twice = "Lantern Marks - Studio\n#G 100bpm 4/4\n\nVS 4\nG | C x2\n";
    let loud = ChartAction::SetBarMark {
        bar: 2,
        mark: BarMark::Dynamic {
            level: "f".into(),
            beat: 1,
        },
        on: true,
    };
    assert_eq!(edited(twice, &loud).as_deref(), Ok("VS 4\nG\ndyn f\nC\nG | C\n"));
    let chord = ChartAction::SetChord {
        bar: 3,
        beat: 1,
        chord: "Em".into(),
    };
    assert_eq!(edited(twice, &chord).as_deref(), Ok("VS 4\nG | C\nEm | C\n"));
}

const AGAIN: &str = "Lantern - Studio\n#G 100bpm 4/4\n\nVS 2\nG\nC\n\nCH 2\nD\nEm\n\nVS\n";

#[test]
fn a_section_renamed_leaves_the_one_that_plays_it_again_its_bars() {
    let name = |section, name: &str| {
        edited(
            AGAIN,
            &ChartAction::NameSection {
                section,
                name: name.into(),
            },
        )
    };
    assert_eq!(name(1, "Tag").as_deref(), Ok("[Tag] 2\nG\nC\n\nCH 2\nD\nEm\n\nVS 2\nG\nC\n"));
    assert_eq!(name(3, "Tag").as_deref(), Ok("VS 2\nG\nC\n\nCH 2\nD\nEm\n\n[Tag] 2\nG\nC\n"));
    assert_eq!(name(2, "Verse").as_deref(), Ok("VS 2\nG\nC\n\nVS 2\nD\nEm\n\nVS 2\nG\nC\n"));
    assert_eq!(
        name(2, "Bridge").as_deref(),
        Ok("VS 2\nG\nC\n\nBR 2\nD\nEm\n\nVS\n"),
        "nothing written out that needn't be"
    );
}

#[test]
fn a_section_moved_plays_as_it_did() {
    let moved = |text: &str, section, to| edited(text, &ChartAction::MoveSection { section, to });
    // Before the one it plays again: its bars go with it.
    assert_eq!(moved(AGAIN, 3, 1).as_deref(), Ok("VS 2\nG\nC\n\nVS 2\nG\nC\n\nCH 2\nD\nEm\n"));
    // Out of a meter and a key it was written before.
    let changing = "Lantern - Studio\n#G 100bpm 3/4\n\nIN 1\nr2.\n\nVS 2\nT4/4 G\nC\n\nCH 1 #A\nA\n";
    assert_eq!(
        moved(changing, 1, 3).as_deref(),
        Ok("VS 2\nT4/4 G\nC\n\nCH 1 #A\nA\n\nIN 1 #G\nT3/4 r2.\n")
    );
    // Past one with words of its own.
    let sung = "Lantern - Studio\n#G 100bpm 4/4\n\nVS 1\nG\n[lyrics lrc]\n@1 Amazing grace\n\nCH 1\nC\n[lyrics lrc]\n@1 Holy night\n";
    assert_eq!(
        moved(sung, 2, 1).as_deref().map(str::trim_end),
        Ok("CH 1\nC\n[lyrics lrc]\n@1 Holy night\n\nVS 1\nG\n[lyrics lrc]\n@1 Amazing grace")
    );
    // No key said before it: C, once there is one.
    let keyless = "Lantern - Studio\n120bpm 4/4\n\nVS 1\nG\n\nCH 1 #A\nA\n";
    assert_eq!(
        edit_text(keyless, &ChartAction::MoveSection { section: 2, to: 1 })
            .as_deref()
            .map(str::trim_end),
        Ok("Lantern - Studio\n120bpm 4/4\n\nCH 1 #A\nA\n\nVS 1 #C\nG")
    );
}

#[test]
fn a_section_played_again_in_another_key_is_never_written_out_in_the_first() {
    let song = "Lantern - Studio\n#G 100bpm 4/4\n\nVS 2\nG\nC\n\nCH 2 #A\nD\nEm\n\nVS\n";
    let chords = |text: &str| -> Vec<String> {
        let page = page_of(text, &tempo(), "x").unwrap();
        page.bars().map(|bar| line(&page, bar.number)).collect()
    };
    let name = ChartAction::NameSection {
        section: 1,
        name: "Tag".into(),
    };
    let named = edit_text(song, &name).expect("written out in A");
    assert_eq!(chords(&named), chords(song), "{named}");
    let added = edit_text(song, &ChartAction::AddBar { after: 0 }).expect("its bars stay its own");
    assert_eq!(chords(&added)[1..], chords(song)[..], "{added}");
}

#[test]
fn a_key_on_a_section_leaves_its_line_played_again() {
    let song = "Lantern - Studio\n#G 100bpm 4/4\n\nVS 4\nG | C x2\n";
    let keyed = edited(song, &ChartAction::SetKey { bar: 1, key: "A".into() });
    assert!(keyed.as_ref().is_ok_and(|text| text.contains("G | C x2")), "{keyed:?}");
}

#[test]
fn a_minor_key_on_a_sharp_or_a_flat_is_set_inside_a_section() {
    let song = "Lantern - Studio\n#G 100bpm 4/4\n\nVS 3\nG\nC\n<< D ; m{ D:44 E:42. } >>\n";
    let key = |bar, key: &str| edited(song, &ChartAction::SetKey { bar, key: key.into() });
    let sharp = key(2, "F#m").expect("set");
    assert_eq!(sharp, "VS 3\nG\n#F#m C\n<< D ; m{ D:44 E:42. } >>\n");
    let at = |text: &str, bar| crate::key_at(&format!("Lantern - Studio\n#G 100bpm 4/4\n\n{text}"), bar);
    assert_eq!((at(&sharp, 1).as_deref(), at(&sharp, 2).as_deref()), (Some("G"), Some("F#m")));
    // A bar of notes has it inside, where its chords are.
    let notes = key(3, "Bbm").expect("set");
    assert_eq!(notes, "VS 3\nG\nC\n<< bBbm D ; m{ D:44 E:42. } >>\n");
    assert_eq!((at(&notes, 2).as_deref(), at(&notes, 3).as_deref()), (Some("G"), Some("Bbm")));
    let whole = format!("Lantern - Studio\n#G 100bpm 4/4\n\n{notes}");
    assert_eq!(
        edit_text(
            &whole,
            &ChartAction::SetKey {
                bar: 3,
                key: String::new()
            }
        )
        .as_deref(),
        Ok(song),
        "and off again"
    );
}

#[test]
fn a_snippet_is_bars_of_a_chart_with_its_key_and_kind_and_reads_alone() {
    let chart = "Lantern - Studio\n#G 100bpm 4/4\n\nVS 2\nG\nC\n\nCH 4\nEm | 'D // C //\nAm7\nD_2 r2\n";
    let snippet = crate::snippet_of(chart, 3, 5, "Chorus turn").expect("bars 3 to 5 are written");
    assert_eq!(snippet, "Chorus turn - Snippet\n#G 100bpm 4/4\n\nCH 3\nEm\n'D // C //\nAm7\n");
    assert!(page_of(&snippet, &tempo(), "Chorus turn").is_ok(), "a snippet reads as a chart");
    assert_eq!(crate::bars_text(&snippet).expect("its bars"), "Em | 'D // C // | Am7");
    assert!(matches!(
        crate::snippet_of(chart, 4, 9, "x"),
        Err(ChartRefusal::NoSuchBar { bar: 9 })
    ));
    let repeated = "Lantern - Studio\n#G 4/4\n\nVS 4\nG | C x2\n";
    let cells = |text: &str, from, to| crate::bars_text(&crate::snippet_of(text, from, to, "x").expect("copied")).expect("its bars");
    assert_eq!(cells(repeated, 1, 4), "G | C | G | C", "a line played twice, as it's played");
    assert_eq!(cells(repeated, 4, 4), "C");
    let sign = "Lantern - Studio\n#G 4/4\n\nVS 3\nG\n%\nC\n\nCH 1\nD\n\nVS\n";
    assert_eq!(cells(sign, 2, 3), "G | C", "a `%` is the bar it plays");
    assert_eq!(cells(sign, 5, 7), "G | % | C", "a section that is a name alone, the bars it plays");
}

#[test]
fn a_snippets_bars_are_written_over_the_bars_from_the_selection_and_past_the_end() {
    let snippet = "Turn - Snippet\n#G 4/4\n\nVS 2\nAm7\nD7\n";
    let bars = crate::bars_text(snippet).expect("its bars");
    let written = edit_text(
        MARKED,
        &ChartAction::WriteBars {
            bar: 2,
            bars: bars.clone(),
        },
    )
    .expect("bar 2 is there");
    let page = page_of(&written, &tempo(), "Lantern Marks").expect("it reads");
    assert_eq!(page.bars().count(), 6, "written over, not added");
    assert_eq!((line(&page, 2), line(&page, 3)), ("Am7@1".to_owned(), "D7@1".to_owned()));
    let past = edit_text(MARKED, &ChartAction::WriteBars { bar: 6, bars }).expect("from the last bar");
    assert_eq!(
        page_of(&past, &tempo(), "Lantern Marks").expect("it reads").bars().count(),
        7,
        "one bar past the end is added"
    );
}

const RESTS: &str = "Lantern Rests - Studio\n#G 100bpm 4/4\n\nVS 8\nG\nR1*6\nC\n";

fn rests_after(action: &ChartAction) -> String {
    let edited = edit_text(RESTS, action).unwrap_or_else(|why| panic!("{action:?}: {why}"));
    let bars = edited.split_once("\n\n").expect("a header").1.to_owned();
    assert!(page_of(&edited, &tempo(), "Lantern Rests").is_ok(), "{edited}");
    bars
}

#[test]
fn an_edit_inside_a_long_rest_leaves_the_rest_whole_around_it() {
    use chart::BarMark;
    assert_eq!(crate::long_rest_at(RESTS, 1), None);
    assert_eq!(crate::long_rest_at(RESTS, 4), Some((2, 7)));
    let mark = |bar, mark| ChartAction::SetBarMark { bar, mark, on: true };
    for (action, want) in [
        (
            ChartAction::SetChord {
                bar: 4,
                beat: 1,
                chord: "D".into(),
            },
            "VS 8\nG\nR1*2 | D | R1*3\nC\n",
        ),
        (ChartAction::AddBar { after: 4 }, "VS 9\nG\nR1*7\nC\n"),
        (ChartAction::RemoveBar { bar: 2 }, "VS 7\nG\nR1*5\nC\n"),
        (ChartAction::RemoveBar { bar: 7 }, "VS 7\nG\nR1*5\nC\n"),
        (ChartAction::SetKey { bar: 4, key: "A".into() }, "VS 8\nG\nR1*2\n#A R1*4\nC\n"),
        (
            ChartAction::SetCue {
                bar: 5,
                cue: "Drums".into(),
            },
            "VS 8\nG\nR1*3\n\"Drums\" R1*3\nC\n",
        ),
        (
            ChartAction::SetCue {
                bar: 2,
                cue: "Drums".into(),
            },
            "VS 8\nG\n\"Drums\" R1*6\nC\n",
        ),
        (mark(2, BarMark::RepeatStart), "VS 8\nG\n|: R1*6\nC\n"),
        (mark(7, BarMark::RepeatEnd { times: 2 }), "VS 8\nG\nR1*6 :|\nC\n"),
        (mark(4, BarMark::Tempo { bpm: 80 }), "VS 8\nG\nR1*2\n->80 R1*4\nC\n"),
    ] {
        assert_eq!(rests_after(&action), want, "{action:?}");
    }
}

#[test]
fn a_long_rest_s_marks_are_its_first_bar_s_and_its_repeat_ends_on_its_last() {
    use chart::BarMark;
    let marked = "Lantern Rests - Studio\n#G 100bpm 4/4\n\nVS 5\nG\n|: [1] R1*3 :|\nC\n";
    assert_eq!(crate::bar_marks(marked, 2), [BarMark::Ending { number: 1 }, BarMark::RepeatStart]);
    assert_eq!(crate::bar_marks(marked, 3), []);
    assert_eq!(crate::bar_marks(marked, 4), [BarMark::RepeatEnd { times: 2 }]);
}

#[test]
fn bars_across_sections_and_meters_rest_in_each() {
    let song = "Lantern Rests - Studio\n#G 100bpm 4/4\n\nVS 3\nG\nC\nD\n\nCH 4\nEm\nC\nT3/4 G\nD\n";
    let rests = |from, to| {
        let mut text = song.to_owned();
        for rest in crate::rests_over(song, from, to).expect("there are such bars") {
            text = edit_text(&text, &rest).unwrap_or_else(|why| panic!("{rest:?}: {why}\n{text}"));
        }
        assert_eq!(
            page_of(&text, &tempo(), "Lantern Rests").expect("it reads").bars().count(),
            7,
            "{text}"
        );
        (1..=7).map(|bar| crate::long_rest_at(&text, bar)).collect::<Vec<_>>()
    };
    let (verse, chorus, waltz) = (Some((2, 3)), Some((4, 5)), Some((6, 7)));
    assert_eq!(rests(2, 7), [None, verse, verse, chorus, chorus, waltz, waltz]);
    assert_eq!(rests(2, 4), [None, verse, verse, None, None, None, None]);
    assert!(crate::rests_over(song, 6, 8).is_err());
}

#[test]
fn bars_are_made_a_long_rest_and_one_is_copied_whole_or_in_part() {
    let written = edit_text(
        MARKED,
        &ChartAction::WriteBars {
            bar: 2,
            bars: "R1*3".into(),
        },
    )
    .expect("bars 2 to 4");
    assert_eq!(crate::long_rest_at(&written, 3), Some((2, 4)), "{written}");
    assert_eq!(
        page_of(&written, &tempo(), "Lantern Marks").expect("it reads").bars().count(),
        6,
        "written over, not added"
    );
    for (from, to, bars) in [(1, 7, "G | R1*6"), (2, 3, "R1*2"), (6, 8, "R1*2 | C"), (4, 4, "r1")] {
        let snippet = crate::snippet_of(RESTS, from, to, "Rests").expect("they are written");
        assert!(snippet.contains(&format!("VS {}\n", to - from + 1)), "{snippet}");
        assert_eq!(crate::bars_text(&snippet).as_deref(), Ok(bars), "bars {from} to {to}");
    }
}

#[test]
fn a_bar_is_made_to_start_a_line_or_a_page_and_let_go() {
    use chart::{BarMark, Starts};
    let at = |starts| BarMark::Break { starts };
    let line = marked(MARKED, 4, at(Starts::Line), true);
    assert!(line.contains("Em | \\break D | C | G"), "{line}");
    assert_eq!(crate::bar_marks(&line, 4), [at(Starts::Line)]);
    // A page instead of the line, not both.
    let page = marked(&line, 4, at(Starts::Page), true);
    assert!(page.contains("Em | \\pageBreak D | C | G"), "{page}");
    assert_eq!(marked(&page, 4, at(Starts::Page), false), MARKED);
    // A chord written on the bar leaves its break.
    let chord = edit_text(
        &line,
        &ChartAction::SetChord {
            bar: 4,
            beat: 1,
            chord: "Am".into(),
        },
    )
    .expect("the bar takes a chord");
    assert_eq!(crate::bar_marks(&chord, 4), [at(Starts::Line)], "{chord}");
}

/// Bars of rest stay bars of rest in the meter they're put in, up to the next
/// one written; what isn't a bar of rest stays as it is.
#[test]
fn a_new_meter_keeps_bars_of_rest_whole() {
    let text = "Lantern Marks - Studio\n#G 100bpm 3/4\n\nVS 4\nG\nr2.\nr2.\nT6/8 r2.\n";
    let four = chart::BarMark::Meter {
        numerator: 4,
        denominator: 4,
        once: false,
    };
    let made = marked(text, 2, four, true);
    assert!(made.ends_with("\nG\nT4/4 r1\nr1\nT6/8 r2.\n"), "{made}");
}

#[test]
fn a_bar_of_notes_takes_a_meter_and_a_break_and_lets_them_go() {
    use chart::{BarMark, Starts};
    const NOTES: &str = "Lantern Marks - Studio\n#G 100bpm 4/4\n\nVS 3\nG\n<< C ; m{ C:52 r4 } >>\nD\n";
    let once = |numerator| BarMark::Meter {
        numerator,
        denominator: 4,
        once: true,
    };
    let three = marked(NOTES, 2, once(3), true);
    assert!(three.contains("\n<< !T3/4 C ; m{ C:52 r4 } >>\n"), "{three}");
    assert_eq!(crate::bar_marks(&three, 2), [once(3)]);
    let page = page_of(&three, &tempo(), "Lantern Marks").expect("it reads");
    assert_eq!(
        [1, 2, 3].map(|n| page.bar(n).expect("the bar").meter),
        [(4, 4), (3, 4), (4, 4)],
        "that bar only"
    );
    for starts in [Starts::Line, Starts::Page] {
        let both = marked(&three, 2, BarMark::Break { starts }, true);
        assert_eq!(crate::bar_marks(&both, 2), [BarMark::Break { starts }, once(3)], "{both}");
        assert_eq!(marked(&both, 2, BarMark::Break { starts }, false), three);
    }
    assert_eq!(marked(&three, 2, once(3), false), NOTES, "taken off: the text as it was");
    let long = edit_text(
        NOTES,
        &ChartAction::SetBarMark {
            bar: 2,
            mark: once(2),
            on: true,
        },
    )
    .expect_err("three beats of notes");
    assert!(long.to_string().contains("longer than a bar of 2/4"), "{long}");
}

/// The clef is the chart's own: it comes back from the notated MIDI the
/// song keeps.
#[test]
fn a_clef_is_kept_in_the_song() {
    let mut fresh = ids(8000);
    let before = song();
    let actions = edit(
        &before,
        "Morning Lantern",
        &ChartAction::SetHeader {
            field: chart::HeaderField::Clef,
            value: "treble".into(),
        },
        &mut fresh,
    )
    .expect("done");
    let after = before.apply_all(&actions).unwrap();
    let text = crate::chart_text(&after, "Morning Lantern").expect("its text");
    assert_eq!(crate::header_of(&text).clef, "treble", "{text}");
}

#[test]
fn a_rit_runs_over_its_bars_and_a_tempo_ends_it() {
    use chart::{BarMark, Gradual};
    let gradual = |change, bars, to| BarMark::Gradual {
        change,
        bars,
        beat: 1,
        until: 0,
        to,
    };
    let rit = marked(MARKED, 1, gradual(Gradual::Rit, 2, Some(70)), true);
    assert!(rit.contains("\nrit 1..+1 ->70\nG\n"), "{rit}");
    assert_eq!(crate::bar_marks(&rit, 1), [gradual(Gradual::Rit, 2, Some(70))]);
    // Another takes its place; a dynamic stays.
    let both = marked(
        &marked(
            &rit,
            1,
            BarMark::Dynamic {
                level: "p".into(),
                beat: 1,
            },
            true,
        ),
        1,
        gradual(Gradual::Accel, 1, None),
        true,
    );
    assert!(
        both.contains("accel 1..+0\n") && both.contains("dyn p\n") && !both.contains("rit"),
        "{both}"
    );
    let back = marked(&both, 2, BarMark::ATempo { beat: 1 }, true);
    assert_eq!(crate::bar_marks(&back, 2), [BarMark::ATempo { beat: 1 }], "{back}");
    let off = marked(&back, 2, BarMark::ATempo { beat: 1 }, false);
    assert!(!off.contains("a tempo"), "{off}");
}

#[test]
fn a_bar_is_closed_with_a_double_line_and_let_go() {
    use chart::{BarMark, Barline, Starts};
    let at = |line| BarMark::Barline { line };
    let double = marked(MARKED, 4, at(Barline::Double), true);
    assert!(double.contains("Em | \\doubleBar D | C | G"), "{double}");
    assert_eq!(crate::bar_marks(&double, 4), [at(Barline::Double)]);
    // One line closes a bar; a break it starts with stays.
    let page = marked(&double, 4, BarMark::Break { starts: Starts::Page }, true);
    let last = marked(&page, 4, at(Barline::Final), true);
    assert!(last.contains("\\finalBar") && !last.contains("\\doubleBar"), "{last}");
    let let_go = marked(&last, 4, at(Barline::Final), false);
    assert_eq!(crate::bar_marks(&let_go, 4), [BarMark::Break { starts: Starts::Page }], "{let_go}");
    assert_eq!(marked(&let_go, 4, BarMark::Break { starts: Starts::Page }, false), MARKED);
}
