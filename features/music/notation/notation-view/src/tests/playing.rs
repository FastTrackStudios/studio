//! What the engraved page lights while the song plays, from one position:
//! the bar playing and, in it, the beat slot sounding (the playback
//! cursor, the playback blue), over the fixture charts.

use std::path::Path;

use crate::engraving::{Engraved, Room, engrave};
use crate::playing::{page_shown, playing, sung};
use chart::ChartPage;
use tempo_map::{TempoMap, TimeSignature};
use theme::look::Look;
use theme::pages::Values;

fn chart(name: &str) -> (Engraved, ChartPage) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../keyflow/keyflow-lang/fixtures/charts")
        .join(name);
    let text = std::fs::read_to_string(path).expect("the fixture chart");
    let engraved = engrave(&text, 1, Room::FULL).expect("engraves");
    let page = chart_editing::page_of(
        &text,
        &TempoMap::constant(
            120.0,
            TimeSignature {
                numerator: 4,
                denominator: 4,
            },
        ),
        "x",
    )
    .expect("a page");
    (engraved, page)
}

const CHARTS: [&str; 4] = ["harbor-lights.kf", "paper-boats.kf", "steady-ground.kf", "two-roads.kf"];

#[test]
fn every_bar_is_lit_on_every_pass_it_plays() {
    for name in CHARTS {
        let (engraved, page) = chart(name);
        for bar in page.bars() {
            let anchor = engraved.geometry.get(&format!("bar:{}", bar.number)).expect("each bar anchored");
            assert!(!bar.plays.is_empty(), "{name}: bar {} plays", bar.number);
            for (start, end) in &bar.plays {
                let lit =
                    playing(&page, &engraved.geometry, (start + end) / 2.0).unwrap_or_else(|| panic!("{name}: bar {} lit", bar.number));
                assert_eq!(lit.bar, bar.number, "{name}");
                assert_eq!(lit.bar_rect, anchor.rect, "{name}: the bar's own box");
            }
        }
    }
}

#[test]
fn nothing_is_lit_before_the_first_bar_or_after_the_last() {
    for name in CHARTS {
        let (engraved, page) = chart(name);
        let first = page.bars().flat_map(|b| b.plays.iter().map(|p| p.0)).fold(f64::INFINITY, f64::min);
        let last = page
            .bars()
            .flat_map(|b| b.plays.iter().map(|p| p.1))
            .fold(f64::NEG_INFINITY, f64::max);
        assert_eq!(playing(&page, &engraved.geometry, first - 0.01), None, "{name}: before bar 1");
        assert_eq!(playing(&page, &engraved.geometry, last + 0.01), None, "{name}: after the end");
        assert_eq!(playing(&page, &engraved.geometry, -1.0), None, "{name}: nowhere");
    }
}

/// Through a bar, the cursor sits on each slot the engraver drew, from its
/// time to the next one's, over the slot, taller than the staff.
#[test]
fn the_cursor_steps_from_slot_to_slot_through_the_bar() {
    let mut stepped = 0;
    for name in CHARTS {
        let (engraved, page) = chart(name);
        for bar in page.bars() {
            let id = format!("bar:{}", bar.number);
            let mut slots: Vec<_> = engraved.geometry.children(&id).filter(|a| a.kind.as_str() == "beat").collect();
            slots.sort_by(|a, b| a.num("tick").total_cmp(&b.num("tick")));
            let Some(first) = slots.first() else { continue };
            let length = f64::from(bar.meter.0) * 1920.0 / f64::from(bar.meter.1);
            let (start, end) = bar.plays[0];
            for (n, slot) in slots.iter().enumerate() {
                let from = slot.num("tick");
                let to = slots.get(n + 1).map_or(length, |next| next.num("tick"));
                let at = start + (end - start) * (from + to) / 2.0 / length;
                let lit = playing(&page, &engraved.geometry, at).expect("lit");
                let beat = lit.beat.unwrap_or_else(|| panic!("{name}: bar {} has a cursor", bar.number));
                assert_eq!(
                    f64::from(beat.tick),
                    from,
                    "{name}: bar {} at {at:.3}s is on the slot at tick {from}",
                    bar.number
                );
                let (cursor, under) = (beat.rect, slot.rect);
                assert!(
                    cursor.x <= under.x + 0.01 && cursor.x + cursor.w >= under.x + under.w - 0.01,
                    "{name}: the cursor covers its slot"
                );
                assert!(
                    cursor.y < under.y && cursor.y + cursor.h > under.y + under.h,
                    "{name}: the cursor reaches past the staff"
                );
                stepped += 1;
            }
            // Its first slot from the bar's very start.
            let lit = playing(&page, &engraved.geometry, start).expect("lit at its start");
            assert_eq!(
                lit.beat.map(|b| f64::from(b.tick)),
                Some(first.num("tick")),
                "{name}: bar {}",
                bar.number
            );
        }
    }
    assert!(stepped > 100, "the fixtures have slots to step through ({stepped})");
}

/// The beat 3 of a plain 4/4 bar of slashes, half way through it.
#[test]
fn half_way_through_a_bar_of_four_slashes_is_beat_three() {
    let found = CHARTS.iter().map(|name| chart(name)).find_map(|(engraved, page)| {
        let four = |bar: &chart::PageBar| {
            let mut ticks: Vec<f64> = engraved
                .geometry
                .children(&format!("bar:{}", bar.number))
                .filter(|a| a.kind.as_str() == "beat")
                .map(|a| a.num("tick"))
                .collect();
            ticks.sort_by(f64::total_cmp);
            bar.meter == (4, 4) && ticks == [0.0, 480.0, 960.0, 1440.0]
        };
        let bar = page.bars().find(|bar| four(bar))?.clone();
        Some((engraved, page, bar))
    });
    let (engraved, page, bar) = found.expect("a 4/4 bar of four slots in the fixtures");
    let (start, end) = bar.plays[0];
    let lit = playing(&page, &engraved.geometry, start + (end - start) * 0.55).expect("lit");
    assert_eq!(lit.bar, bar.number);
    assert_eq!(lit.beat.map(|b| b.tick), Some(960), "beat 3 is 960 ticks in");
}

/// The built-in look draws the bar playing and the beat sounding in the
/// playback blue (#3b82f6), never the arrangement's white play line,
/// which on the chart's white paper can't be seen.
#[test]
fn the_bar_and_the_beat_are_drawn_in_the_playback_blue() {
    let look = Look::fts();
    for role in ["notation.playing", "notation.beat"] {
        let drawn = look
            .pages
            .draw(role, (40.0, 40.0), &Values::new(), "t", look.chrome.text, &mut |_, _| {})
            .unwrap_or_else(|| panic!("FTS draws {role}"));
        let svg = drawn.svg.to_ascii_lowercase();
        assert!(
            svg.contains("#3b82f6") || svg.contains("59,130,246") || svg.contains("59, 130, 246"),
            "{role} is blue: {svg}"
        );
        assert!(!svg.contains("#fafafa"), "{role} isn't the white play line: {svg}");
    }
}

/// Pages being read turn half way through their last bar, and back to a
/// repeat's start the same way; the song's last page stays.
#[test]
fn a_page_turns_half_a_bar_before_it_is_due() {
    let text = format!("Long\n120bpm 4/4 #G\n\nVS 40\n|: {} :|\n", ["G | D | Em | C"; 10].join(" | "));
    let engraved = engrave(
        &text,
        1,
        Room::Paged {
            width: 390.0,
            height: 640.0,
        },
    )
    .expect("engraves");
    let page = chart_editing::page_of(
        &text,
        &TempoMap::constant(
            120.0,
            TimeSignature {
                numerator: 4,
                denominator: 4,
            },
        ),
        "x",
    )
    .expect("a page");
    let tops: Vec<f64> = engraved.pages.iter().map(|page| page.top).collect();
    assert!(tops.len() > 1, "more than a page");
    let shown = |at: f64| page_shown(&page, &engraved.geometry, &tops, at);
    let on = |bar: u32| {
        let y = engraved.geometry.get(&format!("bar:{bar}")).expect("the bar").rect.y;
        tops.iter().copied().rev().find(|top| *top <= y)
    };
    let plays = |bar: u32| page.bars().find(|b| b.number == bar).expect("the bar").plays.clone();
    let last = (1..40).find(|bar| on(*bar) != on(bar + 1)).expect("a last bar on page 1");
    let (start, end) = plays(last)[0];
    assert_eq!(shown(start + 0.1), on(last), "its own page first");
    assert_eq!(shown((start + end) / 2.0), on(last + 1), "turned half way through");
    let passes = plays(40);
    assert_eq!(passes.len(), 2, "played twice");
    assert_eq!(shown(passes[0].1 - 0.1), on(1), "back to the repeat's start");
    assert_eq!(shown(passes[1].1 - 0.1), on(40), "nothing after it: it stays");
}

/// The word being sung is lit from its beat to the next word's, one held
/// over a bar line still, and a repeat's second pass sings the second line.
#[test]
fn the_word_being_sung_is_lit() {
    let text =
        "Sung\n120bpm 4/4 #G\n\nVS 2\n|: G | C :|\n[lyrics lrc]\n@1 One @1:3 two @2:3 three\n[lyrics lrc]\n@1 Four @1:3 _ @2:4 five\n";
    let engraved = engrave(text, 1, Room::FULL).expect("engraves");
    let page = chart_editing::page_of(
        text,
        &TempoMap::constant(
            120.0,
            TimeSignature {
                numerator: 4,
                denominator: 4,
            },
        ),
        "x",
    )
    .expect("a page");
    let word = |line: usize, nth: usize| {
        engraved
            .words
            .iter()
            .filter(|word| word.line == line)
            .nth(nth)
            .unwrap_or_else(|| panic!("a word: {:?}", engraved.words))
    };
    // Half a second a beat, two bars twice.
    let lit = |at: f64| sung(&page, &engraved.words, at);
    assert_eq!(lit(0.2), [word(0, 0).rect]);
    assert_eq!(lit(1.2), [word(0, 1).rect]);
    assert_eq!(lit(2.2), [], "nothing sung yet in bar 2");
    assert_eq!(lit(3.2), [word(0, 2).rect]);
    assert_eq!(lit(4.2), [word(1, 0).rect], "the second pass, the second line");
    assert_eq!(lit(6.2), [word(1, 0).rect], "held into bar 2");
    assert_eq!(lit(7.6), [word(1, 1).rect]);
    let (first, bar) = (word(0, 0).rect, engraved.geometry.get("bar:1").unwrap().rect);
    assert!(first.y > bar.y + bar.h && first.w > 4.0, "under the staff: {first:?} {bar:?}");
}
