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
            pushed: false,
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
                    bar(1, vec![chord(0, 384, "G")]),
                    bar(2, vec![chord(0, 192, "C"), chord(192, 192, "D")]),
                ],
            },
            PageSection {
                name: "Chorus".into(),
                bars: vec![bar(3, vec![chord(0, 384, "Em")])],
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
            pushed: true
        }),
        Ok(())
    );
    assert_eq!(
        page.check(&ChartAction::SetPush {
            bar: 2,
            beat: 2,
            pushed: true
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
