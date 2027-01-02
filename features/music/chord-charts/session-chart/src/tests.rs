use chart::ChartAction;
use chart_document::{ChartDocument, Event};
use marker::MarkId;
use project::{ProjectAction, ProjectState};
use song_chart::SongChartAction;

use crate::{edit, heading, open, section_regions, text_of};

const CHART: &str = "Steady - Keyflow\n#G 92bpm 4/4\n\nVS 4\nG\nC // D //\nEm\nD\n\nCH 2\nC\nD\n";

/// A song charted as Session charts one: the chart laid over it, its
/// sections the song's regions.
fn song() -> ProjectState {
    charted(CHART)
}

fn charted(chart: &str) -> ProjectState {
    let mut next = 100;
    let applied = chart_apply::apply(chart, "Steady", &ProjectState::default(), &mut || {
        next += 1;
        next
    })
    .expect("the chart lays out");
    ProjectState::default().apply_all(&applied.actions).expect("the song")
}

fn regions(project: &ProjectState) -> Vec<(String, MarkId)> {
    section_regions(&project.marks)
        .into_iter()
        .map(|region| (region.name.clone(), region.id))
        .collect()
}

fn chord_ids(document: &ChartDocument) -> Vec<(u64, String)> {
    document.chords().map(|(_, chord)| (chord.id.0, chord.symbol.clone())).collect()
}

#[test]
fn a_song_charted_before_it_was_typed_opens_with_its_sections_its_regions() {
    let song = song();
    let document = open(&song).expect("it has a chart");
    let ids: Vec<MarkId> = document.sections.iter().map(|section| section.region).collect();
    assert_eq!(
        ids,
        regions(&song).into_iter().map(|(_, id)| id).collect::<Vec<_>>(),
        "each section is a region, by id"
    );
    assert_eq!(document.sections.len(), 2);
    assert_eq!(
        chord_ids(&document).iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(),
        ["G", "C", "D", "Em", "D", "C", "D"]
    );
    assert_eq!(open(&ProjectState::default()), None, "a song with no chart has none");
}

#[test]
fn an_edit_is_the_songs_actions_with_the_typed_chart_set_its_ids_kept() {
    let song = song();
    let before = open(&song).expect("a chart");
    let actions = edit(
        &song,
        &ChartAction::SetChord {
            bar: 2,
            beat: 1,
            chord: "Cmaj7".into(),
        },
    )
    .expect("bar 2 has beat 1");
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, ProjectAction::SongChart(SongChartAction::SetDocument { .. }))),
        "{actions:#?}"
    );
    let after = song.apply_all(&actions).expect("the actions run");
    let document = after.chart.document.clone().expect("typed now");
    let (was, now) = (chord_ids(&before), chord_ids(&document));
    assert_eq!(was.len(), now.len());
    assert_eq!(now[1], (was[1].0, "Cmaj7".into()), "the chord changed in place, its id kept");
    assert_eq!(
        now.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        was.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        "every id kept"
    );
    assert_eq!(regions(&after), regions(&song), "the regions untouched");
    // Edited again from the typed chart: the same ids still.
    let again = after
        .apply_all(
            &edit(
                &after,
                &ChartAction::SetChord {
                    bar: 1,
                    beat: 1,
                    chord: "Gmaj7".into(),
                },
            )
            .expect("bar 1"),
        )
        .expect("runs");
    assert_eq!(chord_ids(&again.chart.document.expect("typed"))[0], (was[0].0, "Gmaj7".into()));
}

#[test]
fn a_bar_added_lengthens_its_region_and_every_section_keeps_its_region() {
    let song = song();
    let actions = edit(&song, &ChartAction::AddBar { after: 4 }).expect("after the verse's last bar");
    let after = song.apply_all(&actions).expect("runs");
    let (was, now) = (regions(&song), regions(&after));
    assert_eq!(
        now.iter().map(|(_, id)| *id).collect::<Vec<_>>(),
        was.iter().map(|(_, id)| *id).collect::<Vec<_>>(),
        "the same regions"
    );
    let verse = |p: &ProjectState| section_regions(&p.marks).first().map(|r| r.end - r.start).expect("a verse");
    assert!(
        verse(&after) > verse(&song),
        "the verse is a bar longer: {} → {}",
        verse(&song),
        verse(&after)
    );
    let document = after.chart.document.expect("typed");
    assert_eq!(document.sections[0].bars.len(), 5);
    assert_eq!(
        document.sections.iter().map(|s| s.region).collect::<Vec<_>>(),
        now.iter().map(|(_, id)| *id).collect::<Vec<_>>()
    );
}

#[test]
fn the_text_is_written_from_the_typed_chart_headed_by_its_regions() {
    let song = song();
    let document = open(&song).expect("a chart");
    let text = text_of(&song, &document);
    let page = |text: &str| chart_editing::page_of(text, &song.tempo, "Steady").expect("reads");
    assert_eq!(page(&text).sections.len(), page(CHART).sections.len());
    assert_eq!(page(&text).sections.iter().map(|s| s.bars.len()).collect::<Vec<_>>(), [4, 2]);
    assert!(text.contains("\nVS 4\n") && text.contains("\nCH 2\n"), "{text}");
}

#[test]
fn a_region_is_headed_by_its_kind_or_by_its_own_name() {
    assert_eq!(heading("VS 1"), "VS");
    assert_eq!(heading("CH A"), "CH");
    assert_eq!(heading("Tag"), "Tag", "a kind written in its own case");
    assert_eq!(heading("Last Chorus"), "[Last Chorus]");
    assert_eq!(
        heading("Ode to Joy (Beethoven, orchestrated here)"),
        "[Ode to Joy Beethoven orchestrated here]",
        "what a header can hold"
    );
}

#[test]
fn an_edited_song_saves_with_its_typed_chart_and_opens_as_it_was() {
    let song = song();
    let after = song
        .apply_all(
            &edit(
                &song,
                &ChartAction::SetPush {
                    bar: 2,
                    beat: 3,
                    pushed: true,
                    by: chart::Push::Eighth,
                },
            )
            .expect("bar 2's D"),
        )
        .expect("runs");
    let saved = session_text::to_text(&after);
    assert!(
        saved.contains("chart-header {") && saved.contains("chart-sections ("),
        "the chart typed in the file"
    );
    let opened = session_text::from_text(&saved).expect("reads back");
    assert_eq!(open(&opened), open(&after), "the same typed chart");
    let pushed: Vec<(String, bool)> = open(&opened)
        .expect("a chart")
        .chords()
        .map(|(_, chord)| (chord.symbol.clone(), chord.push.is_some()))
        .collect();
    assert_eq!(pushed[2], ("D".into(), true), "bar 2's D pushed, a field of its own: {pushed:?}");
}

/// Each push is written over the one before it as the song keeps the chart:
/// over a barline, within a bar and at a section's start.
#[test]
fn a_kept_songs_chord_is_pushed_changed_and_put_back() {
    use chart::Push::{Eighth, LateEighth, LateSixteenth, Sixteenth};
    // Each meter with bar 2's two chords filling it, and the second's beat.
    let meters = [
        ("4/4", "C_2 D_2", 3),
        ("3/4", "C_2 D_4", 3),
        ("7/8", "C_2 D_4.", 5),
        ("6/8", "C_4. D_4.", 4),
        ("12/8", "C_2. D_2.", 7),
    ];
    for (meter, two, (bar, beat)) in meters
        .iter()
        .flat_map(|(meter, two, second)| [(2, 1), (2, *second), (3, 1), (5, 1), (1, 1)].map(|place| (*meter, *two, place)))
    {
        let mut song = charted(&CHART.replace("4/4", meter).replace("C // D //", two));
        let was = chart_editing::page(&song, "Steady");
        for (pushed, by) in [
            (true, Sixteenth),
            (true, Eighth),
            (true, Sixteenth),
            (false, Sixteenth),
            (true, LateEighth),
            (true, LateSixteenth),
            (true, Eighth),
            (false, Eighth),
        ] {
            let action = ChartAction::SetPush { bar, beat, pushed, by };
            let text = |song: &ProjectState| text_of(song, &open(song).expect("a chart"));
            let actions = edit(&song, &action).unwrap_or_else(|why| panic!("{action:?}: {why}\n{}", text(&song)));
            song = song.apply_all(&actions).expect("runs");
            // Saved, and read back as the next edit finds it.
            song = session_text::from_text(&session_text::to_text(&song)).expect("reads back");
            let at = open(&song).expect("a chart");
            let pushes = at.chords().filter(|(_, chord)| chord.push.is_some()).count();
            let page = chart_editing::page(&song, "Steady");
            let mut off_beat = page.bars().flat_map(|bar| bar.slots.iter().map(|slot| slot.at % bar.beat_ticks()));
            assert!(
                off_beat.all(|off| off == 0),
                "{meter} {action:?}: every chord on the beat it is written on\n{}",
                text(&song)
            );
            assert_eq!(pushes, usize::from(pushed), "{action:?}\n{}", text(&song));
        }
        assert_eq!(chart_editing::page(&song, "Steady"), was, "{meter} bar {bar} beat {beat}");
    }
}

#[test]
fn the_golden_sessions_chart_opens_with_its_sections_its_regions() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../ui/bench/golden-session/fixture/unbreakable.session"
    ))
    .expect("the fixture");
    let song = session_text::from_text(&text).expect("the golden session reads");
    let document = open(&song).expect("it has a chart");
    // Its regions were edited by hand: 17 of them for the chart's 20
    // sections (no region for its three short "Bars" sections), numbered
    // (`VS 1`) and punctuated (`Ode to Joy (Beethoven, …)`) their own way.
    let regions: Vec<(MarkId, String)> = section_regions(&song.marks)
        .into_iter()
        .map(|region| (region.id, region.name.clone()))
        .collect();
    let bound: Vec<MarkId> = document
        .sections
        .iter()
        .map(|section| section.region)
        .filter(|id| id.0 != 0)
        .collect();
    assert_eq!(bound.len(), regions.len(), "every region is one section's");
    assert_eq!(bound, regions.iter().map(|(id, _)| *id).collect::<Vec<_>>(), "in order");
    assert_eq!(
        document.sections.len() - bound.len(),
        3,
        "the three short sections the song has no region for are unbound"
    );
    assert!(document.chords().count() > 50, "its chords typed");
    assert!(document.bars().all(|(_, bar)| {
        bar.events
            .iter()
            .all(|event| !matches!(event, Event::Chord(c) if c.symbol.is_empty()))
    }));
}

mod structure {
    use item::{Item, ItemId};
    use marker::MarkId;
    use project::{ProjectAction, ProjectState};
    use track::{Track, TrackId};

    use crate::structure::{SongEdit, edit};
    use crate::{open, section_regions};

    const CHART: &str = "Steady - Keyflow\n#G 120bpm 4/4\n\nVS 2\nG\nC\n\nCH 2\nD\nEm\n";

    /// The song laid from its chart, a guitar track with an item starting
    /// in each section and one across the verse's end.
    fn song() -> (ProjectState, [MarkId; 2]) {
        let mut next = 100;
        let applied = chart_apply::apply(CHART, "Steady", &ProjectState::default(), &mut || {
            next += 1;
            next
        })
        .expect("the chart lays out");
        let laid = ProjectState::default().apply_all(&applied.actions).expect("the song");
        let regions: Vec<_> = section_regions(&laid.marks).into_iter().cloned().collect();
        let (verse, chorus) = (&regions[0], &regions[1]);
        let guitar = TrackId(900);
        let items = [
            Item::new(ItemId(901), guitar, "audio", verse.start + 0.5, 1.0),
            Item::new(ItemId(902), guitar, "audio", chorus.start + 0.5, 1.0),
            Item::new(ItemId(903), guitar, "audio", verse.end - 0.5, 1.0),
        ];
        let mut actions = vec![ProjectAction::Track(track::TrackAction::AddTrack {
            track: Track::new(guitar, "Guitar"),
        })];
        actions.extend(items.map(|item| ProjectAction::Item(item::ItemAction::AddItem { item })));
        let song = laid.apply_all(&actions).expect("the items");
        (song, [verse.id, chorus.id])
    }

    fn at(song: &ProjectState, id: u64) -> f64 {
        song.items.get(ItemId(id)).expect("the item").position
    }

    fn done(song: &ProjectState, change: &SongEdit) -> (ProjectState, Vec<String>) {
        let done = edit(song, change).expect("it can be done");
        let applied = song.apply_all(&done.actions).expect("one batch");
        assert!(applied == done.song, "the song it gives is its actions applied");
        (applied, done.needs_a_look.into_iter().map(|look| look.why).collect())
    }

    #[test]
    fn the_chorus_again_is_a_linked_section_after_it_and_the_song_grows_by_it() {
        let (song, [_, chorus]) = song();
        let (after, looks) = done(&song, &SongEdit::Duplicate { region: chorus });
        let chart = open(&after).expect("typed");
        assert_eq!(chart.sections.len(), 3);
        let (first, again) = (&chart.sections[1], &chart.sections[2]);
        assert_eq!(
            first.link.as_ref().map(|l| l.content),
            again.link.as_ref().map(|l| l.content),
            "linked: one content"
        );
        assert_eq!(chart.bars_of(again).len(), 2);
        let regions = section_regions(&after.marks);
        assert_eq!(regions.len(), 3);
        assert_eq!(again.region, regions[2].id, "its own new region, after the chorus");
        assert_eq!(
            (at(&after, 901), at(&after, 902)),
            (at(&song, 901), at(&song, 902)),
            "items before the new section stay"
        );
        assert!(looks.is_empty(), "nothing crosses the chorus's end: {looks:?}");
    }

    #[test]
    fn a_bar_more_in_a_linked_chorus_grows_every_occurrence_and_moves_the_audio_after() {
        let (song, [_, chorus]) = song();
        let (twice, _) = done(&song, &SongEdit::Duplicate { region: chorus });
        let (grown, _) = done(
            &twice,
            &SongEdit::Resize {
                region: chorus,
                at: 1,
                bars: 1,
            },
        );
        let chart = open(&grown).expect("typed");
        assert!(
            chart.sections[1..].iter().all(|s| chart.bars_of(s).len() == 3),
            "both choruses three bars"
        );
        let text = crate::text_of(&grown, &chart);
        assert!(text.contains("CH 3\nD\nr\nEm\n"), "the new bar a rest, in its place: {text}");
        let length = |song: &ProjectState, n: usize| section_regions(&song.marks).get(n).map(|r| r.end - r.start).expect("a region");
        assert!(
            (length(&grown, 1) - length(&twice, 1) - 2.0).abs() < 1e-6,
            "a 4/4 bar at 120 is 2 s"
        );
        assert!((length(&grown, 2) - length(&twice, 2) - 2.0).abs() < 1e-6, "the linked one too");
        assert!(
            (at(&grown, 902) - at(&twice, 902)).abs() < 1e-9,
            "the chorus item starts before the new bar: it stays"
        );
    }

    #[test]
    fn the_chorus_moved_before_the_verse_takes_its_audio_and_an_item_across_is_listed() {
        let (song, [verse, chorus]) = song();
        let (moved, looks) = done(
            &song,
            &SongEdit::Move {
                region: chorus,
                before: Some(verse),
            },
        );
        let chart = open(&moved).expect("typed");
        assert_eq!(
            chart.sections.iter().map(|s| s.region).collect::<Vec<_>>(),
            [chorus, verse],
            "the chart's order is the song's"
        );
        let regions = section_regions(&moved.marks);
        assert_eq!(
            regions.iter().map(|r| r.id).collect::<Vec<_>>(),
            [chorus, verse],
            "the regions reordered, ids kept"
        );
        assert!(
            (at(&moved, 902) - (regions[0].start + 0.5)).abs() < 1e-6,
            "the chorus item went with it"
        );
        assert!(
            (at(&moved, 901) - (regions[1].start + 0.5)).abs() < 1e-6,
            "the verse item with the verse"
        );
        assert!(!looks.is_empty(), "the item across the verse's end needs a look");
        assert!((at(&moved, 903) - at(&song, 903)).abs() < 1e-9, "and isn't moved or cut");
    }

    #[test]
    fn the_verse_taken_out_closes_the_song_up_and_unlink_makes_a_copy() {
        let (song, [verse, chorus]) = song();
        let (out, _) = done(&song, &SongEdit::Remove { region: verse });
        assert_eq!(open(&out).expect("typed").sections.len(), 1);
        assert!(!section_regions(&out.marks).iter().any(|r| r.id == verse));
        let (twice, _) = done(&song, &SongEdit::Duplicate { region: chorus });
        let again = open(&twice).expect("typed").sections[2].region;
        let (apart, _) = done(&twice, &SongEdit::Unlink { region: again });
        assert!(open(&apart).expect("typed").sections[2].link.is_none());
        assert!(edit(&song, &SongEdit::Unlink { region: verse }).is_err(), "the verse isn't linked");
    }

    #[test]
    fn a_chord_written_in_a_linked_chorus_is_its_override_and_it_stays_linked() {
        let (song, [_, chorus]) = song();
        let (twice, _) = done(&song, &SongEdit::Duplicate { region: chorus });
        // Page bars: verse 1-2, chorus 3-4, its linked copy 5-6.
        let actions = crate::edit(
            &twice,
            &chart::ChartAction::SetChord {
                bar: 6,
                beat: 1,
                chord: "Am".to_owned(),
            },
        )
        .expect("it can be written");
        let written = twice.apply_all(&actions).expect("one batch");
        let chart = open(&written).expect("typed");
        assert_eq!(chart.sections.len(), 3, "no section lost: {}", crate::text_of(&written, &chart));
        let again = &chart.sections[2];
        assert!(again.link.is_some(), "still linked: {}", crate::text_of(&written, &chart));
        let text = crate::text_of(&written, &chart);
        assert!(text.contains("= CH"), "{text}");
        assert!(text.contains("bar 2: Am"), "the override, as written: {text}");
        let symbols = |n: usize| {
            chart
                .bars_of(&chart.sections[n])
                .iter()
                .flat_map(|bar| {
                    bar.events
                        .iter()
                        .filter_map(|event| match event {
                            chart_document::Event::Chord(chord) => Some(chord.symbol.clone()),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(symbols(1), ["D", "Em"], "the first chorus is the content, untouched");
        assert_eq!(symbols(2), ["D", "Am"], "this time its own second bar");
    }

    #[test]
    fn words_pasted_into_a_linked_chorus_are_its_own_and_it_stays_linked() {
        let (song, [_, chorus]) = song();
        let (twice, _) = done(&song, &SongEdit::Duplicate { region: chorus });
        let sing = |song: &project::ProjectState, words: &[(u32, u32, &str)]| {
            let syllables = words.iter().map(|(bar, beat, word)| chart::Syllable {
                bar: *bar,
                at: (beat - 1) * chart::TICKS_PER_WHOLE / 4,
                word: (*word).to_owned(),
                starts_line: false,
            });
            let action = chart::ChartAction::SetSyllables {
                verse: 1,
                syllables: syllables.collect(),
            };
            song.apply_all(&crate::edit(song, &action).expect("they can be written"))
                .expect("one batch")
        };
        let written = sing(&twice, &[(5, 1, "All"), (5, 2, "to-"), (6, 1, "ge-"), (6, 3, "ther")]);
        let chart = open(&written).expect("typed");
        assert!(
            chart.sections[2].link.is_some(),
            "still linked: {}",
            crate::text_of(&written, &chart)
        );
        let sung = |song: &project::ProjectState| -> Vec<Vec<String>> {
            let page = chart_editing::page(song, "Song");
            page.bars()
                .map(|bar| bar.sung.iter().map(|sung| sung.word.clone()).collect())
                .collect()
        };
        let had = sung(&twice);
        let has = sung(&written);
        assert_eq!(has[..4], had[..4], "the first chorus keeps its own");
        assert_eq!(has[4..], [vec!["All".to_owned(), "to-".into()], vec!["ge-".into(), "ther".into()]]);
        // One changed leaves the rest.
        let changed = sing(&written, &[(6, 3, "ver")]);
        assert_eq!(
            sung(&changed)[4..],
            [vec!["All".to_owned(), "to-".into()], vec!["ge-".into(), "ver".into()]]
        );
    }

    #[test]
    fn a_chord_written_in_the_first_chorus_is_every_linked_chorus_and_they_stay_linked() {
        let (song, [_, chorus]) = song();
        let (twice, _) = done(&song, &SongEdit::Duplicate { region: chorus });
        let actions = crate::edit(
            &twice,
            &chart::ChartAction::SetChord {
                bar: 4,
                beat: 1,
                chord: "Am".to_owned(),
            },
        )
        .expect("it can be written");
        let written = twice.apply_all(&actions).expect("one batch");
        let chart = open(&written).expect("typed");
        let text = crate::text_of(&written, &chart);
        assert!(chart.sections[2].link.is_some(), "still linked: {text}");
        assert!(text.contains("CH 2 = CH"), "{text}");
        assert_eq!(chart.bars().count(), 4, "the chorus's bars once, not copied: {text}");
    }

    #[test]
    fn the_golden_songs_chorus_again_with_its_own_bar_reads_as_a_link_and_an_override() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../ui/bench/golden-session/fixture/unbreakable.session"
        ))
        .expect("the fixture");
        let song = session_text::from_text(&text).expect("the golden session reads");
        // Its first chorus is region 9, page bars 49 to 56: again, 57 to 64.
        let (twice, _) = done(&song, &SongEdit::Duplicate { region: MarkId(9) });
        let actions = crate::edit(
            &twice,
            &chart::ChartAction::SetChord {
                bar: 62,
                beat: 1,
                chord: "Am".to_owned(),
            },
        )
        .expect("written");
        let written = twice.apply_all(&actions).expect("one batch");
        let chart = open(&written).expect("typed");
        let text = crate::text_of(&written, &chart);
        assert!(text.contains("CH 8\n"), "the first chorus headed bare: {text}");
        assert!(text.contains("CH 8 = CH\nbar 6: Am"), "the link and its override: {text}");
    }
}

#[test]
fn a_songs_bars_keep_their_marks_through_the_typed_chart() {
    use chart::{BarMark, Navigation, Starts};
    let mut song = song();
    let marks = [
        (
            1,
            BarMark::Dynamic {
                level: "mf".into(),
                beat: 1,
            },
        ),
        (2, BarMark::RepeatStart),
        (3, BarMark::Ending { number: 1 }),
        (3, BarMark::RepeatEnd { times: 2 }),
        (4, BarMark::Ending { number: 2 }),
        (4, BarMark::Tempo { bpm: 120 }),
        (
            5,
            BarMark::Meter {
                numerator: 3,
                denominator: 4,
                once: true,
            },
        ),
        (
            6,
            BarMark::Navigation {
                sign: Navigation::DalSegnoAlCoda,
            },
        ),
        (2, BarMark::Break { starts: Starts::Line }),
        (5, BarMark::Break { starts: Starts::Page }),
        (
            4,
            BarMark::Barline {
                line: chart::Barline::Double,
            },
        ),
    ];
    for (bar, mark) in &marks {
        let actions = edit(
            &song,
            &ChartAction::SetBarMark {
                bar: *bar,
                mark: mark.clone(),
                on: true,
            },
        )
        .unwrap_or_else(|why| panic!("{mark:?}: {why}"));
        song = song.apply_all(&actions).expect("the actions run");
    }
    let document = song.chart.document.clone().expect("typed");
    let text = text_of(&song, &document);
    for (bar, mark) in &marks {
        assert!(
            chart_editing::bar_marks(&text, *bar).contains(mark),
            "bar {bar} lost {mark:?}:\n{text}"
        );
    }
    assert_eq!(document.chords().count(), 7, "the chords are the chords they were");
}

#[test]
fn a_songs_bars_rest_as_one_and_stay_the_songs() {
    let mut song = song();
    let text = text_of(&song, &open(&song).expect("a chart"));
    for rest in chart_editing::rests_over(&text, 2, 5).expect("there are such bars") {
        let actions = edit(&song, &rest).unwrap_or_else(|why| panic!("{rest:?}: {why}"));
        song = song.apply_all(&actions).expect("the actions run");
    }
    let text = text_of(&song, &open(&song).expect("a chart"));
    assert_eq!(chart_editing::long_rest_at(&text, 3), Some((2, 4)), "{text}");
    assert_eq!(text.matches("r1").count(), 1, "the chorus's one bar rests alone: {text}");
    assert_eq!(regions(&song).len(), regions(&self::song()).len());
}

#[test]
fn a_songs_chart_heads_with_the_songs_tempo() {
    let song = song();
    let faster = song
        .apply_all(&[ProjectAction::Tempo(tempo_map::TempoAction::SetTempoAt { at: 0.0, bpm: 150.0 })])
        .expect("the tempo changes");
    let text = text_of(&faster, &open(&faster).expect("a chart"));
    assert_eq!(text.lines().nth(1), Some("#G 150bpm 4/4"), "{text}");
}

/// A chart that was only text is given its numbers by the first edit: a
/// section added there shares none of its bars' (a song keeps bars by their
/// numbers, and would keep one of the two).
#[test]
fn a_first_edit_gives_every_bar_a_number_of_its_own() {
    let song = song();
    let add = ChartAction::AddSection {
        after: 1,
        name: "Bridge".into(),
        bars: 4,
    };
    for action in [
        add,
        ChartAction::SetChartText {
            text: format!("{CHART}\nBR 2\nEm\nC // D //\n"),
        },
    ] {
        let after = song.apply_all(&edit(&song, &action).expect("an edit")).expect("runs");
        let document = after.chart.document.expect("typed");
        let mut bars: Vec<u64> = document.bars().map(|(_, bar)| bar.id.0).collect();
        let mut chords: Vec<u64> = document.chords().map(|(_, chord)| chord.id.0).collect();
        let had = (bars.len(), chords.len());
        for ids in [&mut bars, &mut chords] {
            ids.sort_unstable();
            ids.dedup();
        }
        assert_eq!((bars.len(), chords.len()), had, "{action:?}: {document:?}");
    }
}

/// A section the song never comes to (after its `Fine`) has no region; it
/// keeps the name it was written with.
#[test]
fn a_section_never_played_keeps_its_name() {
    let song = charted("Steady\n#G 92bpm 4/4\n\nVS 2\nG\nC\n\nCH 2\nD\n\"D.S. al Fine\" G\n\nOUT 1\n\"Fine\" G\n");
    let add = ChartAction::AddSection {
        after: 3,
        name: "Break".into(),
        bars: 3,
    };
    let after = song.apply_all(&edit(&song, &add).expect("an edit")).expect("runs");
    let text = text_of(&after, &open(&after).expect("typed"));
    assert!(text.contains("\n[Break] 3\n"), "{text}");
}

/// A bar put in before the first moves the chart's item off the start, and
/// the text laid next brings it back there, its content with it.
#[test]
fn a_bar_before_the_first_is_put_in_and_written_on() {
    let song = charted("New\n#C 120bpm 4/4\n\nVS 2\nr1\nr1\n");
    let region = regions(&song)[0].1;
    let grown = crate::structure::edit(&song, &crate::structure::SongEdit::Resize { region, at: 0, bars: 1 })
        .expect("a bar longer")
        .song;
    let text = "New\n#C 120bpm 4/4\n\nVS 3\nG\nr1\nr1\n".to_owned();
    let after = grown
        .apply_all(&edit(&grown, &ChartAction::SetChartText { text }).expect("an edit"))
        .expect("runs");
    let item = chart_editing::chart_item(&after).expect("the chart's item");
    assert_eq!((item.position, item.offset), (0.0, 0.0));
    assert_eq!(chord_ids(&open(&after).expect("typed")).len(), 1);
}

/// The chart's item cut at its start is written whole again by an edit: its
/// chords play where the chart has them.
#[test]
fn an_edit_after_the_charts_item_was_cut_lays_it_from_the_start() {
    let song = song();
    let item = chart_editing::chart_item(&song).expect("the chart's item");
    let cut = ProjectAction::Item(item::ItemAction::TrimItem {
        id: item.id,
        start: 2.0,
        end: item.end(),
    });
    let cut = song.apply_all(&[cut]).expect("cut");
    let chord = ChartAction::SetChord {
        bar: 1,
        beat: 1,
        chord: "Am".into(),
    };
    let after = cut.apply_all(&edit(&cut, &chord).expect("an edit")).expect("runs");
    let laid = chart_editing::chart_item(&after).expect("the chart's item");
    assert_eq!((laid.position, laid.offset, laid.length), (0.0, 0.0, item.length));
}

/// A song whose own tempo changes where its chart says nothing of it keeps
/// its sections on its bars: an edit lays them on the song's tempo.
#[test]
fn an_edit_keeps_the_sections_on_the_songs_own_tempo() {
    let song = song();
    let verse = 4.0 * 4.0 * 60.0 / 92.0;
    let slowed = ProjectAction::Tempo(tempo_map::TempoAction::ReplaceTempoMap {
        bpm: song.tempo.bpm,
        signature: song.tempo.signature,
        points: vec![tempo_map::TempoPoint::new(verse, 60.0)],
    });
    let slowed = song.apply_all(&[slowed]).expect("a slower chorus");
    let chord = ChartAction::SetChord {
        bar: 1,
        beat: 1,
        chord: "Am".into(),
    };
    let once = slowed.apply_all(&edit(&slowed, &chord).expect("an edit")).expect("runs");
    let close = |(start, end): (f64, f64), want: (f64, f64)| (start - want.0).abs() < 1e-6 && (end - want.1).abs() < 1e-6;
    let at = regions_at(&once);
    assert!(
        close(at[0], (0.0, verse)) && close(at[1], (verse, verse + 8.0)),
        "two bars at 60 are eight seconds: {at:?}"
    );
}

/// A tempo written on the chart doesn't change the song's, so the song's
/// sections stay where its bars are, and its bars can be taken out after.
#[test]
fn a_tempo_written_on_the_chart_moves_no_section() {
    let song = song();
    let had = regions_at(&song);
    let mark = ChartAction::SetBarMark {
        bar: 6,
        mark: chart::BarMark::Tempo { bpm: 146 },
        on: true,
    };
    let after = song.apply_all(&edit(&song, &mark).expect("an edit")).expect("runs");
    assert_eq!(regions_at(&after), had);
}

fn regions_at(song: &ProjectState) -> Vec<(f64, f64)> {
    section_regions(&song.marks)
        .iter()
        .map(|region| (region.start, region.end))
        .collect()
}
