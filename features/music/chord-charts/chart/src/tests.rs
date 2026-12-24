use alloc::{string::ToString, vec};

use super::*;

fn bar(number: u32, slots: Vec<Slot>) -> PageBar {
    PageBar {
        number,
        meter: (4, 4),
        slots,
        ..PageBar::default()
    }
}

fn chord(at: u32, length: u32, symbol: &str) -> Slot {
    Slot {
        at,
        length,
        kind: SlotKind::Chord {
            symbol: symbol.to_string(),
            pushed: None,
        },
    }
}

/// Two sections: a verse of two bars (G; C on 1, D on 3), a chorus of one.
fn page() -> ChartPage {
    ChartPage {
        title: "Song".into(),
        meter: (4, 4),
        sections: vec![
            PageSection {
                name: "Verse 1".into(),
                bars: vec![
                    bar(1, vec![chord(0, TICKS_PER_WHOLE, "G")]),
                    bar(
                        2,
                        vec![
                            chord(0, TICKS_PER_WHOLE / 2, "C"),
                            chord(TICKS_PER_WHOLE / 2, TICKS_PER_WHOLE / 2, "D"),
                        ],
                    ),
                ],
            },
            PageSection {
                name: "Chorus".into(),
                bars: vec![bar(3, vec![chord(0, TICKS_PER_WHOLE, "Em")])],
            },
        ],
        ..ChartPage::default()
    }
}

#[test]
fn a_chord_goes_on_a_beat_of_a_bar_that_is_there() {
    let page = page();
    assert_eq!(
        page.check(&ChartAction::SetChord {
            bar: 2,
            beat: 3,
            chord: "Am7".into()
        }),
        Ok(())
    );
    assert_eq!(
        page.check(&ChartAction::SetChord {
            bar: 9,
            beat: 1,
            chord: "A".into()
        }),
        Err(ChartRefusal::NoSuchBar { bar: 9 })
    );
    assert_eq!(
        page.check(&ChartAction::SetChord {
            bar: 1,
            beat: 5,
            chord: "A".into()
        }),
        Err(ChartRefusal::NoSuchBeat { bar: 1, beat: 5 })
    );
    assert_eq!(
        page.check(&ChartAction::SetChord {
            bar: 1,
            beat: 1,
            chord: "H7".into()
        }),
        Err(ChartRefusal::NotAChord { chord: "H7".into() })
    );
    assert_eq!(
        page.check(&ChartAction::SetChord {
            bar: 1,
            beat: 1,
            chord: "".into()
        }),
        Err(ChartRefusal::NotAChord { chord: "".into() })
    );
}

#[test]
fn a_bar_that_shares_its_text_is_refused_with_why() {
    let mut page = page();
    page.sections[0].bars[0].locked = Some("it's written once for both passes".into());
    assert!(matches!(
        page.check(&ChartAction::SetRest { bar: 1, beat: 1 }),
        Err(ChartRefusal::CannotEdit { bar: 1, .. })
    ));
}

#[test]
fn a_push_needs_a_chord_on_its_beat() {
    let page = page();
    assert_eq!(
        page.check(&ChartAction::SetPush {
            bar: 2,
            beat: 3,
            pushed: true,
            by: Push::Eighth
        }),
        Ok(())
    );
    assert_eq!(
        page.check(&ChartAction::SetPush {
            bar: 2,
            beat: 2,
            pushed: true,
            by: Push::Eighth
        }),
        Err(ChartRefusal::NoChordThere { bar: 2, beat: 2 })
    );
    assert_eq!(page.check(&ChartAction::SetRest { bar: 2, beat: 4 }), Ok(()));
}

#[test]
fn bars_are_added_after_one_that_is_there_and_a_sections_last_stays() {
    let page = page();
    assert_eq!(page.check(&ChartAction::AddBar { after: 0 }), Ok(()));
    assert_eq!(page.check(&ChartAction::AddBar { after: 3 }), Ok(()));
    assert_eq!(
        page.check(&ChartAction::AddBar { after: 4 }),
        Err(ChartRefusal::NoSuchBar { bar: 4 })
    );
    assert_eq!(page.check(&ChartAction::RemoveBar { bar: 2 }), Ok(()));
    assert_eq!(
        page.check(&ChartAction::RemoveBar { bar: 3 }),
        Err(ChartRefusal::OnlyBar { bar: 3 })
    );
}

#[test]
fn sections_are_named_and_moved_by_number() {
    let page = page();
    assert_eq!(
        page.check(&ChartAction::NameSection {
            section: 2,
            name: "Tag".into()
        }),
        Ok(())
    );
    assert_eq!(
        page.check(&ChartAction::NameSection {
            section: 2,
            name: "  ".into()
        }),
        Err(ChartRefusal::NoName)
    );
    assert_eq!(
        page.check(&ChartAction::NameSection {
            section: 3,
            name: "Tag".into()
        }),
        Err(ChartRefusal::NoSuchSection { section: 3 })
    );
    assert_eq!(page.check(&ChartAction::MoveSection { section: 2, to: 1 }), Ok(()));
    assert_eq!(
        page.check(&ChartAction::MoveSection { section: 1, to: 0 }),
        Err(ChartRefusal::NoSuchSection { section: 0 })
    );
}

#[test]
fn keys_and_lyrics_go_on_bars() {
    let page = page();
    for key in ["A", "Bb", "F#m", "C"] {
        assert_eq!(page.check(&ChartAction::SetKey { bar: 3, key: key.into() }), Ok(()), "{key}");
    }
    assert_eq!(
        page.check(&ChartAction::SetKey { bar: 3, key: "Hm".into() }),
        Err(ChartRefusal::NotAKey { key: "Hm".into() })
    );
    assert_eq!(
        page.check(&ChartAction::SetLyric {
            bar: 1,
            words: "Light the lantern".into()
        }),
        Ok(())
    );
    assert_eq!(
        ChartPage::default().check(&ChartAction::SetLyric { bar: 1, words: "x".into() }),
        Err(ChartRefusal::NoChart)
    );
}

#[test]
fn the_page_says_what_plays_when() {
    let mut page = page();
    page.sections[1].bars[0].plays = vec![(4.0, 6.0), (10.0, 12.0)];
    assert_eq!(page.playing(11.0).map(|bar| bar.number), Some(3), "its second pass");
    assert_eq!(page.playing(7.0), None);
    assert_eq!(page.section_of(2), Some(1));
}

#[test]
fn actions_read_as_json() {
    let action: ChartAction = serde_json::from_str(r#"{"action": "set_chord", "bar": 3, "beat": 1, "chord": "Em7"}"#).unwrap();
    assert_eq!(
        action,
        ChartAction::SetChord {
            bar: 3,
            beat: 1,
            chord: "Em7".into()
        }
    );
    assert!(action_schema().as_object().is_some());
}

#[test]
fn a_whole_text_passes_the_page_s_rule_even_with_no_chart() {
    let text = ChartAction::SetChartText {
        text: "Song\n120bpm 4/4\n\nVS 1\nG\n".into(),
    };
    assert_eq!(page().check(&text), Ok(()));
    assert_eq!(ChartPage::default().check(&text), Ok(()), "a song with no chart may be given one");
    assert_eq!(
        ChartPage::default().check(&ChartAction::SetRest { bar: 1, beat: 1 }),
        Err(ChartRefusal::NoChart)
    );
}

#[test]
fn a_text_that_does_not_read_says_where() {
    let at = ChartRefusal::DoesNotRead {
        line: 3,
        column: 7,
        why: "unclosed (".into(),
    };
    assert_eq!(at.to_string(), "the chart this makes doesn't read at line 3, column 7: unclosed (");
    assert_eq!(
        ChartRefusal::does_not_read("no bars").to_string(),
        "the chart this makes doesn't read: no bars"
    );
    let old: ChartRefusal =
        serde_json::from_str(r#"{"error":"does_not_read","why":"no bars"}"#).expect("a refusal saved before it had a place still reads");
    assert_eq!(old, ChartRefusal::does_not_read("no bars"));
}

#[test]
fn a_chart_views_action_is_named_as_a_key_binding_writes_it() {
    let step: ChartViewAction = serde_json::from_str(r#"{"action":"step_chart","by":-1}"#).expect("reads");
    assert_eq!(step, ChartViewAction::StepChart { by: -1 });
    let letter = serde_json::to_value(ChartViewAction::ChartLetter { letter: 'C' }).expect("writes");
    assert_eq!(letter, serde_json::json!({"action": "chart_letter", "letter": "C"}));
    let named: ChartViewAction = serde_json::from_str(r#"{"action":"note_input_by_name"}"#).expect("reads");
    assert_eq!(named, ChartViewAction::NoteInputByName);
}

#[test]
fn a_bar_is_marked_with_what_a_chart_can_write_and_nothing_else() {
    let page = page();
    let mark = |bar, mark| page.check(&ChartAction::SetBarMark { bar, mark, on: true });
    assert_eq!(
        mark(
            2,
            BarMark::Dynamic {
                level: "mf".into(),
                beat: 3
            }
        ),
        Ok(())
    );
    assert_eq!(mark(9, BarMark::RepeatStart), Err(ChartRefusal::NoSuchBar { bar: 9 }));
    assert!(matches!(
        mark(
            1,
            BarMark::Dynamic {
                level: "loud".into(),
                beat: 1
            }
        ),
        Err(ChartRefusal::NotAMark { .. })
    ));
    assert_eq!(mark(1, BarMark::Tempo { bpm: 140 }), Ok(()));
    assert!(matches!(mark(1, BarMark::Tempo { bpm: 5 }), Err(ChartRefusal::NotAMark { .. })));
    assert_eq!(
        mark(
            1,
            BarMark::Meter {
                numerator: 7,
                denominator: 8,
                once: false
            }
        ),
        Ok(())
    );
    assert!(matches!(
        mark(
            1,
            BarMark::Meter {
                numerator: 3,
                denominator: 5,
                once: true
            }
        ),
        Err(ChartRefusal::NotAMark { .. })
    ));
    assert!(matches!(
        mark(1, BarMark::RepeatEnd { times: 1 }),
        Err(ChartRefusal::NotAMark { .. })
    ));
    assert!(matches!(mark(1, BarMark::Ending { number: 0 }), Err(ChartRefusal::NotAMark { .. })));
    assert_eq!(
        mark(
            3,
            BarMark::Navigation {
                sign: Navigation::DalSegnoAlCoda
            }
        ),
        Ok(())
    );
}

#[test]
fn a_road_sign_is_read_back_from_its_words() {
    for sign in Navigation::ALL {
        assert_eq!(Navigation::from_words(sign.words()), Some(sign));
    }
    assert_eq!(Navigation::from_words("Let ring"), None);
}

#[test]
fn bars_are_written_from_a_bar_that_is_there() {
    let page = page();
    assert_eq!(
        page.check(&ChartAction::WriteBars {
            bar: 2,
            bars: "C | Am".into()
        }),
        Ok(())
    );
    assert_eq!(
        page.check(&ChartAction::WriteBars { bar: 9, bars: "C".into() }),
        Err(ChartRefusal::NoSuchBar { bar: 9 })
    );
    assert_eq!(
        page.check(&ChartAction::WriteBars { bar: 1, bars: "  ".into() }),
        Err(ChartRefusal::NothingToWrite)
    );
}

#[test]
fn a_chord_may_be_typed_with_its_marks() {
    for chord in ["'G", ">C/D", ">.Gb", "''F#m7"] {
        assert!(crate::is_chord(chord), "{chord}");
    }
    for not in ["'", ">", ">.'", "'H"] {
        assert!(!crate::is_chord(not), "{not}");
    }
}

#[test]
fn two_chords_run_together_are_none() {
    for not in ["CDm", "DmDm", "1Dm", "DmG", "C/DG", "F#A"] {
        assert!(!crate::is_chord(not), "{not}");
    }
    for chord in ["CM7", "CmMaj7", "CAdd9", "BbDim7", "F#m7/C#", "b7/B"] {
        assert!(crate::is_chord(chord), "{chord}");
    }
}

#[test]
fn a_degree_may_be_flat_or_sharp() {
    for chord in ["b7", "#4dim", "'b3maj7", "4/b7"] {
        assert!(crate::is_chord(chord), "{chord}");
    }
    for not in ["b", "#", "b8", "bm", "#G"] {
        assert!(!crate::is_chord(not), "{not}");
    }
}

#[test]
fn a_pickup_is_named_so_and_the_bars_after_it_from_one() {
    let mut page = page();
    let none = ChartAction::SetPickup {
        numerator: 0,
        denominator: 4,
    };
    assert_eq!(page.check(&none), Err(ChartRefusal::NoPickup));
    page.sections[0].bars[0].pickup = true;
    assert_eq!(page.check(&none), Ok(()));
    assert_eq!([1, 2, 3].map(|bar| page.called(bar)), ["Pickup", "Bar 1", "Bar 2"]);
    let third = ChartAction::SetPickup {
        numerator: 1,
        denominator: 3,
    };
    assert!(page.check(&third).is_err());
}
