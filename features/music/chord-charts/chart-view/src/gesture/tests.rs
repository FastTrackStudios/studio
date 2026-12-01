use chart::{PageSection, Slot};

use super::*;

fn bar(number: u32, plays: Vec<(f64, f64)>) -> PageBar {
    PageBar {
        number,
        meter: (4, 4),
        slots: vec![
            Slot { at: 0, length: 192, kind: SlotKind::Chord { symbol: "C".into(), pushed: false } },
            Slot { at: 192, length: 192, kind: SlotKind::Chord { symbol: "G".into(), pushed: true } },
        ],
        plays,
        ..PageBar::default()
    }
}

/// A verse of six bars with words on bar 2, a chorus of two.
fn page() -> ChartPage {
    let mut verse: Vec<PageBar> = (1..=6).map(|n| bar(n, vec![(f64::from(n) * 2.0, f64::from(n) * 2.0 + 2.0)])).collect();
    verse[1].lyric = Some("Light the lan-".into());
    ChartPage {
        meter: (4, 4),
        sections: vec![
            PageSection { name: "Verse".into(), bars: verse },
            PageSection { name: "Chorus".into(), bars: vec![bar(7, vec![(14.0, 16.0), (30.0, 32.0)]), bar(8, vec![(16.0, 18.0)])] },
        ],
        ..ChartPage::default()
    }
}

#[test]
fn a_phone_reads_two_bars_a_row_a_tablet_four() {
    assert_eq!(bars_a_row(390.0), 2);
    assert_eq!(bars_a_row(820.0), 4);
    assert_eq!(bars_a_row(1600.0), 8);
    let rows = rows(&page(), 4);
    assert_eq!(rows.iter().map(|row| row.bars.clone()).collect::<Vec<_>>(), [vec![1, 2, 3, 4], vec![5, 6], vec![7, 8]], "a section starts a row");
    assert!(rows[0].words && !rows[1].words);
    assert_eq!(rows[1].top, HEADING_H + ROW_H + WORDS_H);
    assert_eq!(rows[2].top, rows[1].top + ROW_H + HEADING_H);
}

#[test]
fn the_page_follows_the_playing_bar_a_third_down() {
    let rows = rows(&page(), 2);
    assert_eq!(follow(&rows, Some(1), 600.0), Some(0.0), "the top stays at the top");
    let chorus = rows.iter().find(|row| row.bars.contains(&7)).unwrap().top;
    assert_eq!(follow(&rows, Some(7), 300.0), Some((HEADER_H + chorus - HEADING_H - 100.0).round()));
    assert_eq!(follow(&rows, None, 300.0), None);
}

#[test]
fn a_click_on_a_bar_goes_to_its_next_pass() {
    let page = page();
    let chorus = page.bar(7).unwrap();
    assert_eq!(seek(chorus, 0.0), Some(14.0));
    assert_eq!(seek(chorus, 20.0), Some(30.0), "the pass ahead");
    assert_eq!(seek(chorus, 40.0), Some(14.0), "past both: the first");
    assert_eq!(seek(&PageBar::default(), 0.0), None);
}

#[test]
fn typing_a_chord_a_name_a_key_or_words_ends_in_its_edit() {
    let chord = Typing::Chord { bar: 3, beat: 3 };
    assert_eq!(typed(&chord, "Am", "7"), Typed::Still("Am7".into()));
    assert_eq!(typed(&chord, "Am7", "Backspace"), Typed::Still("Am".into()));
    assert_eq!(typed(&chord, "Am7", "Enter"), Typed::Done(Some(ChartAction::SetChord { bar: 3, beat: 3, chord: "Am7".into() })));
    assert_eq!(typed(&chord, "  ", "Enter"), Typed::Done(None), "nothing typed, nothing done");
    assert_eq!(typed(&chord, "Am", "Escape"), Typed::Cancelled);
    assert_eq!(typed(&chord, "Am", "ArrowLeft"), Typed::Still("Am".into()));
    assert_eq!(typed(&Typing::Section { section: 2 }, "Tag", "Enter"), Typed::Done(Some(ChartAction::NameSection { section: 2, name: "Tag".into() })));
    assert_eq!(typed(&Typing::Key { bar: 9 }, "Bb", "Enter"), Typed::Done(Some(ChartAction::SetKey { bar: 9, key: "Bb".into() })));
    assert_eq!(typed(&Typing::Words { bar: 2 }, "", "Enter"), Typed::Done(Some(ChartAction::SetLyric { bar: 2, words: String::new() })), "nothing clears the words");
}

#[test]
fn keys_on_a_picked_beat() {
    let page = page();
    let bar = page.bar(2).unwrap();
    assert_eq!(on_beat(bar, 3, "e"), OnBeat::Type(Typing::Chord { bar: 2, beat: 3 }, "E".into()), "a chord's letter starts one");
    assert_eq!(on_beat(bar, 3, "r"), OnBeat::Do(ChartAction::SetRest { bar: 2, beat: 3 }));
    assert_eq!(on_beat(bar, 3, "'"), OnBeat::Do(ChartAction::SetPush { bar: 2, beat: 3, pushed: false }), "pushed already: the push comes off");
    assert_eq!(on_beat(bar, 1, "'"), OnBeat::Do(ChartAction::SetPush { bar: 2, beat: 1, pushed: true }));
    assert_eq!(on_beat(bar, 1, "+"), OnBeat::Do(ChartAction::AddBar { after: 2 }));
    assert_eq!(on_beat(bar, 1, "-"), OnBeat::Do(ChartAction::RemoveBar { bar: 2 }));
    assert_eq!(on_beat(bar, 1, "x"), OnBeat::Nothing);
    assert_eq!(beat_of(bar, 192), 3);
}

#[test]
fn a_heading_dropped_on_another_moves_its_section() {
    assert_eq!(drop_section(2, 1), Some(ChartAction::MoveSection { section: 2, to: 1 }));
    assert_eq!(drop_section(1, 1), None);
}
