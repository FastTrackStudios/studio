extern crate std;
use std::{string::ToString, vec, vec::Vec};

use marker::{MarkId, Region};

use super::{ArrangementAction::*, *};

/// 120 bpm in 4/4: bar n starts at (n − 1) × 2 s; a count-in's bar −1 at −2 s.
fn bar_start(bar: i32) -> f64 {
    let index = if bar > 0 { bar - 1 } else { bar };
    f64::from(index) * 2.0
}

fn bar_at(at: f64) -> i32 {
    let index = (at / 2.0).floor() as i32;
    if index >= 0 { index + 1 } else { index }
}

fn page(first_bar: i32, bars: u32) -> Page {
    Page {
        first_bar,
        bars,
        tracks: Vec::new(),
    }
}

#[test]
fn set_item_style() {
    assert_eq!(Arrangement::default().item_style, ItemStyle::Outlined);
    let filled = Arrangement::default().apply(&SetItemStyle { style: ItemStyle::Filled }).unwrap();
    assert_eq!(filled.item_style, ItemStyle::Filled);
}

#[test]
fn set_page_and_stop_paging() {
    let paged = Arrangement::default().apply(&SetPage { page: Some(page(9, 8)) }).unwrap();
    assert_eq!(paged.page, Some(page(9, 8)));
    assert_eq!(paged.apply(&SetPage { page: None }).unwrap().page, None);
}

#[test]
fn set_page_is_refused_without_bars_or_at_bar_zero() {
    assert_eq!(
        Arrangement::default().apply(&SetPage { page: Some(page(1, 0)) }),
        Err(ArrangementError::NoBars)
    );
    assert_eq!(
        Arrangement::default().apply(&SetPage { page: Some(page(0, 4)) }),
        Err(ArrangementError::NoBarZero)
    );
}

#[test]
fn bars_are_counted_with_no_bar_zero() {
    assert_eq!((add_bars(1, 4), add_bars(-1, 1), add_bars(2, -2), add_bars(-4, 4)), (5, 1, -1, 1));
    assert_eq!(
        (page_of(1, 4), page_of(4, 4), page_of(5, 4), page_of(-1, 4), page_of(-5, 4)),
        (1, 1, 5, -4, -8)
    );
}

#[test]
fn a_page_holds_a_bar_a_moment_or_steps_on() {
    let by_bar = frame_page(PageAt::Bar(6), 4, None, bar_at, bar_start).unwrap();
    assert_eq!((by_bar.first_bar, by_bar.last_bar, by_bar.from, by_bar.to), (5, 8, 8.0, 16.0));
    assert_eq!((by_bar.shown_from, by_bar.shown_to), (7.5, 16.5), "a quarter of a bar either side");
    assert_eq!(frame_page(PageAt::Time(9.0), 4, None, bar_at, bar_start).unwrap().first_bar, 5);
    assert_eq!(
        frame_page(PageAt::Step { from: 5, by: 2 }, 4, None, bar_at, bar_start)
            .unwrap()
            .first_bar,
        13
    );
}

#[test]
fn a_page_is_kept_inside_the_song() {
    assert_eq!(
        frame_page(PageAt::Step { from: 1, by: -3 }, 4, None, bar_at, bar_start)
            .unwrap()
            .first_bar,
        1
    );
    assert_eq!(frame_page(PageAt::Bar(99), 4, Some(30), bar_at, bar_start).unwrap().first_bar, 29);
}

#[test]
fn frame_page_refusals() {
    assert_eq!(
        frame_page(PageAt::Bar(1), 0, None, bar_at, bar_start),
        Err(ArrangementError::NoBars)
    );
    assert_eq!(
        frame_page(PageAt::Bar(0), 4, None, bar_at, bar_start),
        Err(ArrangementError::NoBarZero)
    );
    assert!(matches!(
        frame_page(PageAt::Time(f64::NAN), 4, None, bar_at, bar_start),
        Err(ArrangementError::NotATime { .. })
    ));
}

fn sections() -> Vec<Region> {
    vec![
        Region::new(MarkId(1), 8.0, 24.0, "Verse"),
        Region::new(MarkId(2), 24.0, 40.0, "Chorus"),
        Region::new(MarkId(3), 56.0, 72.0, "chorus "),
    ]
}

#[test]
fn a_span_from_seconds_bars_or_a_section() {
    let seconds = resolve_span(&SpanAsk::Seconds { from: -1.0, to: 5.0 }, bar_start, &[]).unwrap();
    assert_eq!((seconds.start, seconds.end), (0.0, 5.0));
    let bars = resolve_span(&SpanAsk::Bars { first: 8, last: 5 }, bar_start, &[]).unwrap();
    assert_eq!((bars.start, bars.end), (8.0, 16.0), "either order, to the end of the last");
    let second_chorus = resolve_span(
        &SpanAsk::Section {
            name: "Chorus".to_string(),
            nth: 2,
        },
        bar_start,
        &sections(),
    )
    .unwrap();
    assert_eq!(second_chorus.start, 56.0);
    let first = resolve_span(
        &SpanAsk::Section {
            name: "verse".to_string(),
            nth: 0,
        },
        bar_start,
        &sections(),
    )
    .unwrap();
    assert_eq!(first.start, 8.0, "nth 0 is the first");
}

#[test]
fn resolve_span_refusals() {
    assert_eq!(
        resolve_span(&SpanAsk::Seconds { from: 5.0, to: 5.0 }, bar_start, &[]),
        Err(ArrangementError::EmptySpan { from: 5.0, to: 5.0 })
    );
    assert_eq!(
        resolve_span(&SpanAsk::Bars { first: 0, last: 2 }, bar_start, &[]),
        Err(ArrangementError::NoBarZero)
    );
    assert_eq!(
        resolve_span(
            &SpanAsk::Section {
                name: "Bridge".to_string(),
                nth: 1
            },
            bar_start,
            &sections()
        ),
        Err(ArrangementError::NoSuchSection {
            name: "Bridge".to_string(),
            nth: 1
        })
    );
    let _ = action_schema();
}

#[test]
fn arming_a_tool_names_it_and_changes_nothing_here() {
    let before = Arrangement::default();
    assert_eq!(
        before.apply(&ArmTool {
            tool: "fts.zoom".to_string()
        }),
        Ok(before.clone()),
        "the window's tool host holds it"
    );
    assert_eq!(before.apply(&ArmTool { tool: " ".to_string() }), Err(ArrangementError::NoTool));
}
