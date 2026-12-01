use chart::{PageBar, PageSection, Slot};

use super::*;
use crate::geometry::{Anchor, Rect, Value};

fn bar(number: u32, slots: Vec<Slot>) -> PageBar {
    PageBar { number, meter: (4, 4), slots, ..PageBar::default() }
}

fn chord(at: u32, symbol: &str, pushed: bool) -> Slot {
    Slot { at, length: 96, kind: SlotKind::Chord { symbol: symbol.into(), pushed } }
}

/// Three bars of 4/4: G; C on 1 and D pushed on 3; Em.
fn page() -> ChartPage {
    ChartPage {
        title: "Song".into(),
        meter: (4, 4),
        sections: vec![PageSection {
            name: "Verse".into(),
            bars: vec![bar(1, vec![chord(0, "G", false)]), bar(2, vec![chord(0, "C", false), chord(192, "D", true)]), bar(3, vec![chord(0, "Em", false)])],
        }],
        ..ChartPage::default()
    }
}

fn anchor(id: &str, kind: &str, fields: &[(&str, f64)]) -> Anchor {
    Anchor {
        id: id.into(),
        kind: kind.into(),
        rect: Rect::default(),
        parent: None,
        fields: fields.iter().map(|(n, v)| ((*n).to_owned(), Value::Num(*v))).collect(),
    }
}

fn geometry() -> Geometry {
    Geometry {
        anchors: vec![
            anchor("page:1", "page", &[("number", 1.0)]),
            anchor("bar:2", "bar", &[("number", 2.0)]),
            anchor("bar:3", "bar", &[("number", 3.0)]),
            anchor("beat:2.960", "beat", &[("bar", 2.0), ("tick", 960.0), ("beat", 3.0)]),
            anchor("chord:2.960", "chord", &[("bar", 2.0), ("tick", 960.0), ("beat", 3.0)]),
            anchor("cue:1", "cue", &[("bar", 3.0)]),
        ],
        ..Geometry::default()
    }
}

fn beat(bar: u32, beat: u32) -> Editing {
    Editing { selected: Selected::Beat { bar, beat }, typing: None }
}

fn plain() -> Held {
    Held::default()
}

const SHIFT: Held = Held { shift: true, ctrl: false, alt: false };
const CTRL: Held = Held { shift: false, ctrl: true, alt: false };

#[test]
fn a_press_on_a_chord_or_a_beat_selects_that_beat() {
    let geometry = geometry();
    assert_eq!(press(&geometry, &Editing::default(), &["chord:2.960", "beat:2.960", "bar:2"], plain()).selected, Selected::Beat { bar: 2, beat: 3 });
    assert_eq!(press(&geometry, &Editing::default(), &["beat:2.960", "bar:2"], plain()).selected, Selected::Beat { bar: 2, beat: 3 });
}

#[test]
fn a_press_on_a_bar_or_a_mark_in_it_selects_the_bar_and_the_page_nothing() {
    let geometry = geometry();
    assert_eq!(press(&geometry, &beat(2, 1), &["bar:3", "page:1"], plain()).selected, Selected::Bar(3));
    assert_eq!(press(&geometry, &Editing::default(), &["cue:1", "page:1"], plain()).selected, Selected::Bar(3));
    assert_eq!(press(&geometry, &beat(2, 1), &["page:1"], plain()).selected, Selected::Nothing);
    assert_eq!(press(&geometry, &beat(2, 1), &[], plain()).selected, Selected::Nothing);
}

#[test]
fn a_shift_press_selects_the_bars_between() {
    let geometry = geometry();
    assert_eq!(press(&geometry, &Editing { selected: Selected::Bar(3), typing: None }, &["bar:2"], SHIFT).selected, Selected::Bars { from: 2, to: 3 });
}

#[test]
fn a_press_drops_a_chord_half_typed() {
    let typing = Editing { selected: Selected::Beat { bar: 2, beat: 1 }, typing: Some("Am".into()) };
    assert_eq!(press(&geometry(), &typing, &["bar:3"], plain()).typing, None);
}

#[test]
fn arrows_move_by_beat_across_barlines_and_stop_at_the_ends() {
    let page = page();
    assert_eq!(key(&page, &beat(1, 4), "ArrowRight", plain()).editing.selected, Selected::Beat { bar: 2, beat: 1 });
    assert_eq!(key(&page, &beat(2, 1), "ArrowLeft", plain()).editing.selected, Selected::Beat { bar: 1, beat: 4 });
    assert_eq!(key(&page, &beat(3, 4), "ArrowRight", plain()).editing.selected, Selected::Beat { bar: 3, beat: 4 });
    assert_eq!(key(&page, &beat(1, 1), "ArrowLeft", plain()).editing.selected, Selected::Beat { bar: 1, beat: 1 });
    assert_eq!(key(&page, &Editing { selected: Selected::Bar(2), typing: None }, "ArrowRight", plain()).editing.selected, Selected::Bar(3));
}

#[test]
fn ctrl_arrows_move_by_bar_and_shift_arrows_extend() {
    let page = page();
    assert_eq!(key(&page, &beat(1, 3), "ArrowRight", CTRL).editing.selected, Selected::Beat { bar: 2, beat: 1 });
    assert_eq!(key(&page, &Editing { selected: Selected::Bar(1), typing: None }, "ArrowRight", SHIFT).editing.selected, Selected::Bars { from: 1, to: 2 });
    assert_eq!(key(&page, &Editing { selected: Selected::Bars { from: 1, to: 2 }, typing: None }, "ArrowRight", SHIFT).editing.selected, Selected::Bars { from: 1, to: 3 });
}

#[test]
fn a_chord_is_typed_on_a_beat_and_put_with_enter() {
    let page = page();
    let started = key(&page, &beat(2, 3), "k", CTRL);
    assert_eq!(started.editing.typing.as_deref(), Some(""));
    let typed = ["A", "m", "7"].iter().fold(started.editing, |editing, k| key(&page, &editing, k, plain()).editing);
    assert_eq!(typed.typing.as_deref(), Some("Am7"));
    let put = key(&page, &typed, "Enter", plain());
    assert_eq!(put.action, Some(ChartAction::SetChord { bar: 2, beat: 3, chord: "Am7".into() }));
    assert_eq!(put.editing, beat(2, 3));
}

#[test]
fn a_root_letter_on_a_beat_starts_typing_with_it() {
    let started = key(&page(), &beat(1, 1), "f", plain());
    assert_eq!(started.editing.typing.as_deref(), Some("F"));
    assert_eq!(started.action, None);
}

#[test]
fn space_puts_and_goes_to_the_next_beat_and_tab_to_the_next_bar() {
    let page = page();
    let typing = Editing { selected: Selected::Beat { bar: 1, beat: 4 }, typing: Some("D7".into()) };
    let spaced = key(&page, &typing, " ", plain());
    assert_eq!(spaced.action, Some(ChartAction::SetChord { bar: 1, beat: 4, chord: "D7".into() }));
    assert_eq!(spaced.editing, Editing { selected: Selected::Beat { bar: 2, beat: 1 }, typing: Some(String::new()) });
    let tabbed = key(&page, &Editing { selected: Selected::Beat { bar: 1, beat: 2 }, typing: Some("C".into()) }, "Tab", plain());
    assert_eq!(tabbed.editing.selected, Selected::Beat { bar: 2, beat: 1 });
    // Nothing typed: Space only moves.
    assert_eq!(key(&page, &Editing { selected: Selected::Beat { bar: 1, beat: 1 }, typing: Some(String::new()) }, " ", plain()).action, None);
}

#[test]
fn backspace_and_escape_while_typing() {
    let page = page();
    let typing = Editing { selected: Selected::Beat { bar: 1, beat: 1 }, typing: Some("Am".into()) };
    assert_eq!(key(&page, &typing, "Backspace", plain()).editing.typing.as_deref(), Some("A"));
    let dropped = key(&page, &typing, "Escape", plain());
    assert_eq!((dropped.editing, dropped.action), (beat(1, 1), None));
    assert_eq!(key(&page, &beat(1, 1), "Escape", plain()).editing.selected, Selected::Nothing);
}

#[test]
fn delete_rests_a_beat_and_removes_a_bar() {
    let page = page();
    assert_eq!(key(&page, &beat(2, 3), "Delete", plain()).action, Some(ChartAction::SetRest { bar: 2, beat: 3 }));
    assert_eq!(key(&page, &Editing { selected: Selected::Bar(2), typing: None }, "Delete", plain()).action, Some(ChartAction::RemoveBar { bar: 2 }));
    assert_eq!(key(&page, &Editing { selected: Selected::Bars { from: 1, to: 2 }, typing: None }, "Delete", plain()).action, None, "no action removes a range yet");
}

#[test]
fn a_quote_pushes_a_chord_or_takes_its_push_off() {
    let page = page();
    assert_eq!(key(&page, &beat(2, 1), "'", plain()).action, Some(ChartAction::SetPush { bar: 2, beat: 1, pushed: true }));
    assert_eq!(key(&page, &beat(2, 3), "'", plain()).action, Some(ChartAction::SetPush { bar: 2, beat: 3, pushed: false }));
}

#[test]
fn insert_adds_a_bar_after_and_selects_it() {
    let out = key(&page(), &beat(2, 3), "Insert", plain());
    assert_eq!(out.action, Some(ChartAction::AddBar { after: 2 }));
    assert_eq!(out.editing.selected, Selected::Bar(3));
}

#[test]
fn the_status_line_says_where_and_what_is_typed() {
    assert_eq!(status(&Editing::default()), "Nothing selected");
    assert_eq!(status(&Editing { selected: Selected::Beat { bar: 5, beat: 3 }, typing: Some("Am".into()) }), "Bar 5, beat 3 · chord: Am▏");
    assert_eq!(status(&Editing { selected: Selected::Bars { from: 2, to: 4 }, typing: None }), "Bars 2 to 4");
}

#[test]
fn every_gesture_is_listed() {
    assert_eq!(GESTURES.len(), 16);
}
