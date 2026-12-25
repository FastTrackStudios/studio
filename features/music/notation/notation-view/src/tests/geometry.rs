//! The geometry the engraved page publishes, over every fixture chart:
//! each bar of the chart is one anchor, each chord symbol sits at the bar
//! and beat the chart writes it on, and a press at an anchor finds it.

use std::path::{Path, PathBuf};

use crate::engraving::{Engraved, Room, engrave};
use chart::{ChartPage, SlotKind};
use tempo_map::{TempoMap, TimeSignature};
use tool::Point;

fn fixtures() -> Vec<(String, String)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../keyflow/keyflow-lang/fixtures/charts");
    let mut found: Vec<PathBuf> = std::fs::read_dir(&folder)
        .expect("the fixture charts")
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "kf"))
        .collect();
    found.sort();
    found
        .into_iter()
        .map(|p| {
            (
                p.file_stem().unwrap().to_string_lossy().into_owned(),
                std::fs::read_to_string(&p).unwrap(),
            )
        })
        .collect()
}

fn page(text: &str) -> ChartPage {
    chart_editing::page_of(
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
    .expect("a page")
}

#[test]
fn every_bar_of_the_chart_is_one_anchor() {
    for (name, text) in fixtures() {
        let engraved = engrave(&text, 1, Room::FULL).unwrap_or_else(|why| panic!("{name}: {why}"));
        let bars: Vec<u32> = page(&text).bars().map(|b| b.number).collect();
        let mut anchored: Vec<u32> = engraved.geometry.of_kind("bar").map(|a| a.num("number") as u32).collect();
        anchored.sort_unstable();
        assert_eq!(anchored, bars, "{name}");
        assert_eq!(engraved.geometry.revision, 1);
        assert!(engraved.pages.iter().all(|p| !p.pieces.is_empty()), "{name}: each page an SVG");
    }
}

#[test]
fn every_chord_symbol_is_at_the_bar_and_beat_the_chart_writes_it_on() {
    for (name, text) in fixtures() {
        let engraved = engrave(&text, 1, Room::FULL).unwrap();
        let page = page(&text);
        let mut wrong = Vec::new();
        let mut unjudged = Vec::new();
        for chord in engraved.geometry.of_kind("chord") {
            let (bar, beat) = (chord.num("bar") as u32, chord.num("beat"));
            // A bar whose chord line doesn't fill it is the page's own bug
            // (keyflow's ChordBar in 6/8 with a push, a pull or triplets:
            // #956), so it can't judge where a symbol belongs.
            if page
                .bar(bar)
                .is_some_and(|b| b.slots.iter().map(|s| s.length).sum::<u32>() != b.beats() * b.beat_ticks())
            {
                unjudged.push(bar);
                continue;
            }
            let written = page.bar(bar).is_some_and(|b| {
                b.slots.iter().any(|slot| {
                    matches!(slot.kind, SlotKind::Chord { .. })
                        && ((f64::from(slot.at) / f64::from(b.beat_ticks()) + 1.0) - beat).abs() < 0.26
                })
            });
            if !written {
                wrong.push(format!("{} ({}) at bar {bar} beat {beat}", chord.id, chord.text("written")));
            }
        }
        assert!(wrong.is_empty(), "{name}: symbols with no chord written there: {wrong:#?}");
        unjudged.dedup();
        assert!(unjudged.is_empty(), "{name}: bars whose page line doesn't fill them: {unjudged:?}");
        assert!(engraved.geometry.of_kind("chord").count() > 0, "{name} has chord symbols");
    }
}

#[test]
fn a_press_at_an_anchor_finds_it_and_ids_are_unique() {
    for (name, text) in fixtures() {
        let geometry = engrave(&text, 1, Room::FULL).unwrap().geometry;
        let mut ids: Vec<&str> = geometry.anchors.iter().map(|a| a.id.as_str()).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), before, "{name}: ids are unique");
        for anchor in &geometry.anchors {
            let middle = Point {
                x: anchor.rect.x + anchor.rect.w / 2.0,
                y: anchor.rect.y + anchor.rect.h / 2.0,
            };
            assert!(
                geometry.at(middle).iter().any(|a| a.id == anchor.id),
                "{name}: {} is under its own middle",
                anchor.id
            );
        }
    }
}

#[test]
fn ids_survive_an_edit_elsewhere() {
    let (_, text) = fixtures()
        .into_iter()
        .find(|(name, _)| name == "steady-ground")
        .expect("the number chart");
    let before = engrave(&text, 1, Room::FULL).unwrap().geometry;
    // A chord changed in the last chorus: the verse's bars and chords keep their ids and boxes.
    let edited = text.replacen(
        "4 5 1_4. 1_4. 5'\n[lyrics lrc]\n@1 Hold on @3 to the steady @5 ground\n@6 Hold @7 on @8 _",
        "4 5 1_4. 1_4. 6m\n[lyrics lrc]\n@1 Hold on @3 to the steady @5 ground\n@6 Hold @7 on @8 _",
        1,
    );
    assert_ne!(edited, text, "the edit applies");
    let after = engrave(&edited, 2, Room::FULL).unwrap().geometry;
    for id in ["bar:1", "bar:5", "chord:5.0", "bar:16"] {
        assert_eq!(before.get(id).map(|a| a.rect), after.get(id).map(|a| a.rect), "{id}");
    }
}

#[test]
fn a_text_that_does_not_read_is_an_error_not_a_page() {
    assert!(engrave("Broken\n120bpm 4/4\n\nVS 1\nG\nC\n", 1, Room::FULL).is_err());
}

#[test]
fn a_page_fitted_to_a_width_scales_its_geometry_with_it() {
    let (_, text) = fixtures().into_iter().next().unwrap();
    let full = engrave(&text, 1, Room::FULL).unwrap();
    let zoom = crate::engraving::fit_width(700.0, crate::engraving::A4_WIDTH);
    assert!(zoom < 1.0, "{zoom}");
    assert_eq!(Room::for_width(700.0), Room::Page { zoom });
    let fitted = engrave(&text, 1, Room::Page { zoom }).unwrap();
    assert!(
        fitted.pages[0].width <= 700.0 - 2.0 * crate::engraving::FIT_MARGIN + 0.5,
        "{}",
        fitted.pages[0].width
    );
    for id in ["bar:1", "bar:5"] {
        let (a, b) = (full.geometry.get(id).unwrap().rect, fitted.geometry.get(id).unwrap().rect);
        assert!(
            (b.x - a.x * zoom).abs() < 0.01 && (b.w - a.w * zoom).abs() < 0.01,
            "{id} scales: {a:?} {b:?}"
        );
    }
    assert_eq!(
        crate::engraving::fit_width(5000.0, crate::engraving::A4_WIDTH),
        1.0,
        "never above 100%"
    );
}

#[test]
fn a_phone_s_width_lays_the_chart_out_again_as_one_column_that_fits() {
    let room = Room::for_width(390.0);
    let Room::Reflow { width } = room else {
        panic!("a phone reflows: {room:?}")
    };
    let column = width * crate::engraving::SCALE;
    for (name, text) in fixtures() {
        let engraved = engrave(&text, 1, room).unwrap_or_else(|why| panic!("{name}: {why}"));
        assert_eq!(engraved.pages.len(), 1, "{name}: one column, no page breaks");
        assert!(
            (engraved.pages[0].width - column).abs() < 0.5,
            "{name}: the column is the room's width"
        );
        assert_eq!(
            engraved.geometry.of_kind("bar").count(),
            page(&text).bars().count(),
            "{name}: every bar still there"
        );
        let off: Vec<&str> = engraved
            .geometry
            .of_kind("bar")
            .filter(|bar| bar.rect.x + bar.rect.w > column + 0.5)
            .map(|bar| bar.id.as_str())
            .collect();
        assert!(off.is_empty(), "{name}: bars off the column: {off:?}");
    }
}

#[test]
fn a_phone_s_column_is_as_wide_as_the_screen_and_a_page_keeps_its_margin() {
    use crate::engraving::{COLUMN_MARGIN, SCALE, VIEW_MARGIN};
    let (room, margin) = Room::for_view(390.0);
    let Room::Reflow { width } = room else {
        panic!("a phone reflows: {room:?}")
    };
    assert_eq!(margin, COLUMN_MARGIN);
    assert!((width * SCALE + 2.0 * margin - 390.0).abs() < 0.01, "{width}");
    let (room, margin) = Room::for_view(1000.0);
    assert_eq!((room, margin), (Room::for_width(1000.0 - 2.0 * VIEW_MARGIN), VIEW_MARGIN));
}

#[test]
fn a_phone_s_chart_has_as_many_bars_a_line_as_the_page() {
    // The widest line of each: a plain chart's four, on both.
    let widest = |text: &str, room| {
        let geometry = engrave(text, 1, room).unwrap().geometry;
        let mut lines = std::collections::BTreeMap::<i64, usize>::new();
        for bar in geometry.of_kind("bar") {
            *lines.entry(bar.rect.y.round() as i64).or_default() += 1;
        }
        lines.into_values().max().unwrap_or(0)
    };
    for (name, text) in fixtures() {
        assert_eq!(widest(&text, Room::for_view(390.0).0), widest(&text, Room::FULL), "{name}");
    }
}

#[test]
fn the_whole_first_line_is_across_every_view() {
    let run = "C m{ C:416 D E F G A B C:5 B:4 A G F E D C D }";
    let texts = [
        ("new", "#C 120bpm 4/4\n\nVS 4\nr1 r1 r1 r1\n".to_owned()),
        (
            "long",
            format!("Long - Test\n#C 100bpm 4/4\n\nVS 8\n{run} {run} {run} {run}\nF#m7b5 Bbmaj9/D Ebsus4 Abmaj7#11\n"),
        ),
    ];
    for (name, text) in &texts {
        for (width, height) in [
            (320.0, 568.0),
            (375.0, 667.0),
            (393.0, 852.0),
            (430.0, 932.0),
            (852.0, 393.0),
            (820.0, 1180.0),
            (1024.0, 768.0),
        ] {
            let (view, margin) = Room::for_view(width);
            let phone = crate::engraving::COLUMN_MARGIN;
            for (room, margin) in [
                (view, margin),
                (Room::paged(width, height), phone),
                (Room::strip(width, height), phone),
            ] {
                let engraved = engrave(text, 1, room).unwrap();
                let bars: Vec<_> = engraved.geometry.of_kind("bar").map(|bar| bar.rect).collect();
                let top = bars[0].y;
                let right = bars
                    .iter()
                    .filter(|bar| (bar.y - top).abs() < 2.0)
                    .map(|bar| bar.x + bar.w)
                    .fold(0.0, f64::max);
                assert!(right + 2.0 * margin <= width + 1.0, "{name} at {width}, {room:?}: ends at {right}");
            }
        }
    }
}

#[test]
fn a_phone_s_staff_is_as_large_as_four_bars_a_line_let_it_be() {
    let staff = |text: &str| {
        engrave(text, 1, Room::for_view(402.0).0)
            .unwrap()
            .geometry
            .of_kind("bar")
            .next()
            .unwrap()
            .rect
            .h
    };
    for (name, text) in fixtures() {
        let staff = staff(&text);
        assert!((21.0..24.0).contains(&staff), "{name}: {staff} px");
    }
    // Bars too full for it keep the line they are on, in a smaller staff.
    let run = "C m{ C:416 D E F G A B C:5 B:4 A G F E D C D }";
    let dense = format!("Dense - Test\n#C 100bpm 4/4\n\nVS 4\n{run} {run} {run} {run}\n");
    let (close, wide) = (
        engrave(&dense, 1, Room::for_view(402.0).0).unwrap(),
        engrave(
            &dense,
            1,
            Room::Reflow {
                width: crate::engraving::READING_WIDTH,
            },
        )
        .unwrap(),
    );
    let lines = |engraved: &crate::engraving::Engraved| {
        let tops: std::collections::BTreeSet<i64> = engraved.geometry.of_kind("bar").map(|bar| bar.rect.y.round() as i64).collect();
        tops.len()
    };
    assert_eq!(lines(&close), lines(&wide));
}

#[test]
fn a_phone_s_pages_fit_the_screen_and_hold_every_bar_whole() {
    use crate::engraving::{COLUMN_GAP, NEXT_PAGE_SHOWS};
    let (width, height) = (390.0, 690.0);
    // Upright, and on its side.
    for ((name, text), (width, height)) in fixtures()
        .into_iter()
        .flat_map(|fixture| [(fixture.clone(), (width, height)), (fixture, (844.0, 293.0))])
    {
        let engraved = engrave(&text, 1, Room::paged(width, height)).unwrap();
        for (n, page) in engraved.pages.iter().enumerate() {
            // The last has no page after it to show the start of.
            let after = if n + 1 == engraved.pages.len() {
                0.0
            } else {
                COLUMN_GAP + NEXT_PAGE_SHOWS
            };
            assert!(
                page.width <= width && page.height + after <= height,
                "{name}: {} by {}",
                page.width,
                page.height
            );
        }
        assert_eq!(
            engraved.geometry.of_kind("bar").count(),
            page(&text).bars().count(),
            "{name}: every bar still there"
        );
        for bar in engraved.geometry.of_kind("bar") {
            assert!(
                engraved
                    .pages
                    .iter()
                    .any(|page| bar.rect.y >= page.top && bar.rect.y + bar.rect.h <= page.top + page.height),
                "{name}: {} is on one page: {:?}",
                bar.id,
                bar.rect
            );
        }
        for page in &engraved.pages {
            let holds = engraved
                .geometry
                .of_kind("bar")
                .any(|bar| bar.rect.y >= page.top && bar.rect.y < page.top + page.height);
            assert!(holds, "{name} at {width} by {height}: no page without music, the title's too");
        }
    }
    assert!(engrave(&fixtures()[0].1, 1, Room::paged(width, height)).unwrap().pages.len() > 1);
}

/// Edited, a phone's column is one sheet, as large as its pages were: no
/// page's end between two lines, and paper down to the view's end.
#[test]
fn a_column_being_edited_has_no_page_s_end_in_it() {
    let (width, height) = (390.0, 690.0);
    for (name, text) in fixtures() {
        let paged = engrave(&text, 1, Room::paged(width, height)).unwrap();
        let strip = engrave(&text, 1, Room::strip(width, height)).unwrap();
        assert_eq!(strip.pages.len(), 1, "{name}");
        let sizes = |engraved: &Engraved| -> Vec<(f64, f64)> {
            let bars = engraved.geometry.of_kind("bar");
            bars.map(|bar| (bar.rect.w.round(), bar.rect.h.round())).collect()
        };
        assert_eq!(sizes(&strip), sizes(&paged), "{name}: every bar the size it was");
        let last = |engraved: &Engraved| engraved.geometry.of_kind("bar").map(|bar| bar.rect.y).fold(0.0, f64::max);
        assert!(last(&strip) <= last(&paged) + 0.5, "{name}: no line further down");
        assert!(strip.pages[0].height > height - 12.0, "{name}: paper to the view's end");
    }
}

#[test]
fn a_page_turns_to_the_next_and_back_and_no_further() {
    use crate::turned;
    let tops = [0.0, 600.0, 1200.0];
    assert_eq!(turned(&tops, 0.0, true), Some(600.0));
    assert_eq!(turned(&tops, 602.0, true), Some(1200.0));
    assert_eq!(turned(&tops, 1200.0, true), None);
    assert_eq!(turned(&tops, 1200.0, false), Some(600.0));
    assert_eq!(turned(&tops, 0.0, false), None);
    // Part way down a page, back is to its top.
    assert_eq!(turned(&tops, 700.0, false), Some(600.0));
}

#[test]
fn a_turn_the_browser_never_set_out_on_is_finished_and_any_other_is_left() {
    use crate::stalled;
    assert!(stalled(0.0, 0.0, 687.0) && stalled(0.0, 1.0, 687.0), "asked, and still there");
    assert!(!stalled(0.0, 90.0, 687.0), "on its way");
    assert!(!stalled(0.0, 687.0, 687.0), "arrived");
    assert!(!stalled(687.0, 687.0, 687.0), "there already");
    assert!(stalled(687.0, 687.0, 0.0), "back, too");
}

#[test]
fn every_section_label_names_its_section_and_its_first_bar() {
    for ((name, text), room) in fixtures()
        .into_iter()
        .flat_map(|fixture| [(fixture.clone(), Room::FULL), (fixture, Room::for_view(390.0).0)])
    {
        let geometry = engrave(&text, 1, room).unwrap().geometry;
        let page = page(&text);
        let labels: Vec<_> = geometry.of_kind("section").collect();
        assert!(!labels.is_empty(), "{name} has section labels");
        for label in labels {
            let n = label.num("section") as usize;
            let section = page
                .sections
                .get(n.wrapping_sub(1))
                .unwrap_or_else(|| panic!("{name}: {} names section {n}", label.id));
            assert_eq!(
                label.num("bar") as u32,
                section.bars[0].number,
                "{name}: {} is left of {}'s first bar",
                label.id,
                section.name
            );
        }
        for bar in page.bars() {
            let anchored = geometry.get(&format!("bar:{}", bar.number)).map(|a| a.num("section") as u32);
            assert_eq!(anchored, page.section_of(bar.number), "{name}: bar {}'s section", bar.number);
        }
    }
}

#[test]
fn every_measure_number_names_the_bar_it_numbers() {
    for (name, text) in fixtures() {
        let geometry = engrave(&text, 1, Room::FULL).unwrap().geometry;
        let numbers: Vec<_> = geometry.of_kind("measure-number").collect();
        assert!(!numbers.is_empty(), "{name} has measure numbers");
        for number in numbers {
            let bar = geometry
                .get(&format!("bar:{}", number.num("bar") as u32))
                .unwrap_or_else(|| panic!("{name}: {} names no bar", number.id));
            assert!(
                bar.rect.x > number.rect.x && (bar.rect.y - number.rect.y).abs() < 60.0,
                "{name}: {} is beside bar {}",
                number.id,
                bar.num("number")
            );
        }
    }
}

/// A music stand's zoom: a whole page and the first line of the next in
/// the view's height, above 100% on a tall pane, never wider than it.
#[test]
fn a_stands_page_and_the_next_pages_first_line_fill_the_height() {
    use crate::engraving::{PAGE_GAP, standing_zoom};
    let (_, text) = fixtures()
        .into_iter()
        .map(|(_, text)| (engrave(&text, 1, Room::FULL).map(|e| e.pages.len()).unwrap_or(0), text))
        .find(|(pages, _)| *pages >= 2)
        .expect("a fixture of two pages");
    let full = engrave(&text, 1, Room::FULL).expect("engraved");
    let (width, height, margin) = (1440.0, 1690.0, 16.0);
    let zoom = standing_zoom(&full, width, height, margin);
    assert!(zoom > 1.0, "a tall pane: above 100% ({zoom})");
    let page = &full.pages[0];
    assert!(page.height * zoom < height - 2.0 * margin, "the whole first page shows");
    assert!(
        page.height * zoom + PAGE_GAP > height * 0.8,
        "and fills most of it, the rest for the next page's first line"
    );
    assert!(page.width * zoom <= width - 2.0 * margin, "never wider than the pane");
    let narrow = standing_zoom(&full, 600.0, height, margin);
    assert!(
        (full.pages[0].width * narrow - (600.0 - 2.0 * margin)).abs() < 1.0,
        "a narrow pane: fitted to its width"
    );
}

#[test]
fn what_the_pointer_is_over_is_picked_and_outlined_where_it_is_drawn() {
    use crate::gesture::{Selected, picked, rect_of};
    let (_, text) = fixtures().into_iter().next().expect("a fixture chart");
    let engraved = engrave(&text, 1, Room::FULL).unwrap();
    let geometry = &engraved.geometry;
    let chords: Vec<_> = geometry.of_kind("chord").cloned().collect();
    assert!(!chords.is_empty());
    for chord in &chords {
        let over = picked(geometry, &[chord.id.as_str()]);
        assert!(matches!(over, Selected::Beat { .. }), "a chord is its beat: {over:?}");
        assert!(rect_of(geometry, over).is_some(), "{over:?} is drawn somewhere");
    }
    let bar = geometry.of_kind("bar").next().expect("a bar");
    let over = picked(geometry, &[bar.id.as_str()]);
    assert_eq!(rect_of(geometry, over), Some(bar.rect), "a bar outlined by its own box");
    assert_eq!(picked(geometry, &[]), Selected::Nothing);
    assert_eq!(rect_of(geometry, Selected::Bar(9999)), None, "a bar not on the page");
}

/// A snippet is engraved its own size: one sheet as tall as its music,
/// no title over it, and each bar's box on its staff (the bars were a
/// scratch page's height off, and the boxes over the chord symbols).
#[test]
fn a_snippet_is_one_sheet_its_musics_size_with_its_bars_on_it() {
    let text = "Turn - Snippet\n#D 92bpm 4/4\n\nVS 4\nBm7 // A //\nG // 'D //\nEm7\nA7sus\n";
    let engraved = engrave(text, 1, Room::Snippet { width: 595.0 }).expect("engraves");
    assert_eq!(engraved.pages.len(), 1, "one sheet");
    let sheet = &engraved.pages[0];
    assert!(sheet.height < 250.0, "as tall as its music, not a scratch page: {}", sheet.height);
    assert!(!sheet.svg().contains("Turn"), "no title over it");
    let bars: Vec<_> = engraved.geometry.of_kind("bar").collect();
    assert_eq!(bars.len(), 4);
    for bar in bars {
        let (top, bottom) = (bar.rect.y, bar.rect.y + bar.rect.h);
        assert!(
            top >= sheet.top && bottom <= sheet.top + sheet.height,
            "bar {} at {top}..{bottom}, the sheet {}..{}",
            bar.num("number"),
            sheet.top,
            sheet.top + sheet.height
        );
        // Its staff, not its chord symbols: the staff's lines are drawn
        // across its box (the music sits in the sheet's lower part, under
        // the symbols).
        assert!(
            top > sheet.top + 20.0,
            "bar {} sits under its chord symbols: {top}",
            bar.num("number")
        );
    }
}

#[test]
fn a_bars_selection_takes_in_only_what_is_drawn_in_that_bar() {
    use crate::gesture::{Selected, elements_of};
    let mut strays = Vec::new();
    for (name, text) in fixtures() {
        let engraved = engrave(&text, 1, Room::FULL).unwrap_or_else(|why| panic!("{name}: {why}"));
        let geometry = &engraved.geometry;
        for bar in geometry.of_kind("bar") {
            let number = bar.num("number") as u32;
            let rect = bar.rect;
            let taken = elements_of(geometry, Selected::Bar(number));
            for id in &taken {
                let element = geometry.get(id).expect("an anchor");
                // A hairpin or an ending is its first bar's, however far it runs.
                let runs = ["hairpin", "volta"].contains(&element.kind.as_ref());
                let across = if runs { 2.0 } else { element.rect.w / 2.0 };
                let middle = (element.rect.x + across, element.rect.y + element.rect.h / 2.0);
                // A chord pushed over the barline is drawn in the bar before:
                // its bar is the chart's (counted below).
                if element.kind.as_ref() == "chord" {
                    continue;
                }
                // A dynamic or a text at a line's start is drawn before its
                // first bar (left of the clef): the bar it comes before.
                let before = ["dynamic", "text"].contains(&element.kind.as_ref()) && middle.0 < rect.x && middle.0 >= rect.x - 50.0;
                let inside = (before || middle.0 >= rect.x - 2.0)
                    && middle.0 <= rect.x + rect.w + 2.0
                    && (middle.1 - (rect.y + rect.h / 2.0)).abs() < 80.0;
                if !inside {
                    strays.push(format!(
                        "{name}: bar {number} takes {id} ({}) drawn at {middle:?}, outside {rect:?}",
                        element.kind
                    ));
                }
            }
            let chords = geometry.of_kind("chord").filter(|c| c.num("bar") as u32 == number).count();
            let taken_chords = taken.iter().filter(|id| id.starts_with("chord:")).count();
            assert_eq!(taken_chords, chords, "{name}: bar {number}'s chord symbols");
        }
    }
    assert!(strays.is_empty(), "{}", strays.join("\n"));
}

/// Two charts engraved the same (`ENGRAVED_SAME=<a.kf>:<b.kf>`): the same
/// pages, and every element named on them (chord symbols with their bar
/// and beat, rests, ties, cues, marks, words) in the same place and size.
/// What a chart rebuilt from scratch is held to against its original.
#[test]
#[ignore = "compares two charts named by ENGRAVED_SAME"]
fn two_charts_engrave_the_same() {
    let Some(pair) = std::env::var_os("ENGRAVED_SAME") else { return };
    let pair = pair.to_string_lossy().into_owned();
    let (a, b) = pair.split_once(':').expect("ENGRAVED_SAME=<a.kf>:<b.kf>");
    let read = |path: &str| {
        let text = std::fs::read_to_string(path).expect("the chart");
        let engraved = engrave(&text, 1, Room::FULL).unwrap_or_else(|why| panic!("{path}: {why}"));
        let mut named: Vec<String> = engraved
            .geometry
            .anchors
            .iter()
            .filter(|anchor| anchor.kind.as_ref() != "page")
            .map(|anchor| {
                let r = anchor.rect;
                // Where and what is drawn; not the text it came from (a
                // line's `x2` copies have none of their own).
                format!("{} {} @{:.0},{:.0} {:.0}x{:.0}", anchor.id, anchor.kind, r.x, r.y, r.w, r.h)
            })
            .collect();
        named.sort();
        (engraved.pages.len(), named)
    };
    let (pages_a, named_a) = read(a);
    let (pages_b, named_b) = read(b);
    let only_a: Vec<&String> = named_a.iter().filter(|n| !named_b.contains(n)).collect();
    let only_b: Vec<&String> = named_b.iter().filter(|n| !named_a.contains(n)).collect();
    eprintln!(
        "pages {pages_a} / {pages_b}; elements {} / {}; differ {} / {}",
        named_a.len(),
        named_b.len(),
        only_a.len(),
        only_b.len()
    );
    for n in only_a.iter().take(40) {
        eprintln!("  only in {a}: {n}");
    }
    for n in only_b.iter().take(40) {
        eprintln!("  only in {b}: {n}");
    }
    assert!(
        pages_a == pages_b && only_a.is_empty() && only_b.is_empty(),
        "the two charts engrave differently"
    );
}

/// A chart's pages as Keyflow engraves them, written as SVG
/// (`ENGRAVE_SVG=<chart.kf>:<folder>`, `page-1.svg`…): what a side by side
/// of two charts is made from.
#[test]
#[ignore = "writes the pages of the chart ENGRAVE_SVG names"]
fn a_charts_pages_written_as_svg() {
    let Some(asked) = std::env::var_os("ENGRAVE_SVG") else { return };
    let asked = asked.to_string_lossy().into_owned();
    let (chart, folder) = asked.split_once(':').expect("ENGRAVE_SVG=<chart.kf>:<folder>");
    let text = std::fs::read_to_string(chart).expect("the chart");
    let engraved = engrave(&text, 1, Room::FULL).expect("it engraves");
    std::fs::create_dir_all(folder).expect("the folder");
    for (n, page) in engraved.pages.iter().enumerate() {
        std::fs::write(Path::new(folder).join(format!("page-{}.svg", n + 1)), page.svg()).expect("written");
    }
}

#[test]
fn a_selection_of_every_note_of_a_beam_draws_the_beam() {
    use crate::gesture::{Selected, elements_of};
    let engraved = engrave("Song\n\nVS 1\n>C_8 >C_8 >C_8 >C_8 C_2\n", 1, Room::FULL).expect("it engraves");
    let colour = peniko::Color::from_rgb8(0, 120, 215);
    let taken = elements_of(&engraved.geometry, Selected::Bar(1));
    let ids: Vec<&str> = taken.iter().map(String::as_str).collect();
    let together = crate::engraving::highlight(&engraved, &ids, colour)
        .expect("the bar drawn")
        .commands
        .len();
    // One at a time, no beam is all chosen: the bar's beam is what's more.
    let alone: usize = ids
        .iter()
        .filter_map(|id| crate::engraving::highlight(&engraved, &[id], colour))
        .map(|scene| scene.commands.len())
        .sum();
    assert!(
        together > alone,
        "the bar's elements together draw {together} paints, one by one {alone}: no beam"
    );
}

#[test]
fn every_notehead_and_rest_is_its_own_anchor_where_its_music_is() {
    let text = "Song\n120bpm 4/4 #C\n\nVS 2\n| << C ; m{ <C:4 E:4 G:4>4 r4 D:48 F#:48 <C:4 D:4>4 } >> | << C ; m{ E:62. r4 } ; m{ C:42 r2 } >> |\n";
    let engraved = engrave(text, 1, Room::FULL).expect("it engraves");
    let of = |kind: &str| -> Vec<String> { engraved.geometry.of_kind(kind).map(|a| a.id.to_string()).collect() };
    let notes = of("note");
    let first: Vec<&str> = notes.iter().map(String::as_str).filter(|id| id.starts_with("note:1.")).collect();
    assert_eq!(
        first,
        [
            "note:1.0.0.0",
            "note:1.0.0.1",
            "note:1.0.0.2",
            "note:1.0.960.0",
            "note:1.0.1200.0",
            "note:1.0.1440.0",
            "note:1.0.1440.1"
        ],
        "all: {notes:?}"
    );
    assert!(
        notes.contains(&"note:2.0.0.0".to_owned()) && notes.contains(&"note:2.1.0.0".to_owned()),
        "a high note is its own staff's: {notes:?}"
    );
    assert_eq!(of("rest").len(), 3, "{:?}", of("rest"));
    // A chord's heads are one above another, each a space high.
    let at = |id: &str| engraved.geometry.get(id).expect(id).rect;
    let (low, mid) = (at("note:1.0.0.0"), at("note:1.0.0.1"));
    assert!(
        (low.y - mid.y - low.h).abs() < 0.1 && low.x == mid.x && low.h > 2.0,
        "{low:?} {mid:?}"
    );
    // Chosen whole, a chord is drawn with its stem; one head, without.
    let paints = |ids: &[&str]| {
        crate::engraving::highlight(&engraved, ids, peniko::Color::from_rgb8(0, 120, 215))
            .expect("drawn")
            .commands
            .len()
    };
    let heads = ["note:1.0.0.0", "note:1.0.0.1", "note:1.0.0.2"];
    assert!(paints(&heads) > heads.iter().map(|id| paints(&[id])).sum::<usize>());
}

#[test]
fn a_bars_selection_takes_its_accents() {
    use crate::gesture::{Selected, elements_of};
    let engraved = engrave("Song\n\nVS 2\n>Dm_2 ~ Dm_8 >C/D_4 >Dm_8 ~\nDm\n", 1, Room::FULL).expect("it engraves");
    let marks: Vec<String> = engraved
        .geometry
        .anchors
        .iter()
        .filter(|a| a.kind.as_ref() == "mark")
        .map(|a| format!("{} bar {} at {:?}", a.id, a.num("bar"), a.rect))
        .collect();
    let taken = elements_of(&engraved.geometry, Selected::Bar(1));
    let accents = taken.iter().filter(|id| id.starts_with("mark:")).count();
    assert_eq!(accents, 3, "bar 1 takes {taken:?}; the marks: {marks:#?}");
}

/// A long chart: `sections` verses of eight bars.
fn long(sections: usize) -> String {
    std::iter::once("Long\n120bpm 4/4 #G\n".to_owned())
        .chain((0..sections).map(|_| "\nVS 8\nG | D | Em | C | G | D | Em | C\n".to_owned()))
        .collect()
}

#[test]
fn a_chord_written_changes_a_few_pieces_of_its_page_and_none_of_another() {
    let text = long(19);
    let at = text.find("Em").expect("a chord");
    let after = format!("{}Bm7{}", &text[..at], &text[at + 2..]);
    let (before, after) = (
        engrave(&text, 1, Room::FULL).expect("engraves"),
        engrave(&after, 2, Room::FULL).expect("engraves"),
    );
    assert!(before.pages.len() > 1 && before.pages.len() == after.pages.len());
    let new_on = |n: usize| {
        let had: std::collections::HashSet<&str> = before.pages[n].pieces.iter().map(|piece| piece.key.as_str()).collect();
        after.pages[n]
            .pieces
            .iter()
            .filter(|piece| !had.contains(piece.key.as_str()))
            .count()
    };
    let first = new_on(0);
    assert!(
        (1..=before.pages[0].pieces.len() / 4).contains(&first),
        "{first} of {} pieces are new",
        before.pages[0].pieces.len()
    );
    for n in 1..before.pages.len() {
        assert_eq!(new_on(n), 0, "page {}", n + 1);
    }
}

#[test]
fn every_piece_of_a_page_has_its_own_name() {
    for (name, text) in fixtures() {
        for page in engrave(&text, 1, Room::FULL).expect("engraves").pages {
            let names: std::collections::HashSet<&str> = page.pieces.iter().map(|piece| piece.key.as_str()).collect();
            assert_eq!(names.len(), page.pieces.len(), "{name}");
        }
    }
}

/// A bar of eighths has its seven beats, each a place to click, and a chord
/// over the beat it is written on; so does a bar in another meter after it.
#[test]
fn a_bar_s_beats_are_its_meter_s_with_its_chords_over_them() {
    let sevens = "Seven - A\n#G 97bpm 7/8\n\nVS 3\nG\nC // D /////\nT4/4 C // D //\n";
    let fours = "Four - A\n#G 97bpm 4/4\n\nVS 3\nG\nT7/8 C // D /////\nT4/4 C // D //\n";
    for (text, meters) in [(sevens, [7, 7, 4]), (fours, [4, 7, 4])] {
        let geometry = engrave(text, 1, Room::FULL).unwrap().geometry;
        let of = |kind: &str, bar: usize| {
            let mut found: Vec<(f64, f64)> = geometry
                .of_kind(kind)
                .filter(|a| a.num("bar") as usize == bar)
                .map(|a| (a.num("beat"), a.rect.x))
                .collect();
            found.sort_by(|a, b| a.0.total_cmp(&b.0));
            found
        };
        for (n, count) in meters.into_iter().enumerate() {
            let beats: Vec<f64> = of("beat", n + 1).iter().map(|(beat, _)| *beat).collect();
            assert_eq!(beats, (1..=count).map(f64::from).collect::<Vec<_>>(), "bar {} of {text}", n + 1);
        }
        for bar in [2, 3] {
            let (beats, chords) = (of("beat", bar), of("chord", bar));
            assert_eq!(
                chords.iter().map(|(beat, _)| *beat).collect::<Vec<_>>(),
                [1.0, 3.0],
                "bar {bar} of {text}"
            );
            let off = |beat: &(f64, f64)| (beat.1 - chords[1].1).abs();
            let nearest = beats.iter().min_by(|a, b| off(a).total_cmp(&off(b))).unwrap();
            assert_eq!(nearest.0, 3.0, "bar {bar}: D over the third slash: {beats:?} {chords:?}");
        }
    }
}

#[test]
fn what_is_edited_is_brought_into_view_however_short_the_view_is() {
    use crate::{brought_in, in_view};
    // A phone on its side with the palette open leaves 101 px; upright, a desktop.
    for height in [40.0, 101.0, 260.0, 700.0] {
        for span in [(700.0, 717.0), (700.0, 760.0), (10.0, 27.0)] {
            let to = brought_in(span, height);
            assert!(
                in_view(span, to, height) || span.0 < 60.0 || span.1 - span.0 > height,
                "{span:?} at {to} in {height}"
            );
            assert!(
                to <= span.0 && (span.1 <= to + height || span.1 - span.0 > height),
                "{span:?} at {to} in {height}"
            );
        }
    }
    assert_eq!(
        brought_in((700.0, 717.0), 700.0),
        580.0,
        "a tall view shows the lines before it too"
    );
    assert!(!in_view((700.0, 717.0), 640.0 + 5.0, 700.0) && in_view((700.0, 717.0), 600.0, 700.0));
    assert!(in_view((300.0, 317.0), 0.0, 0.0), "a view with no size yet is left at the top");
}

#[test]
fn a_tuplet_of_any_size_adds_up_and_the_beat_after_it_is_on_the_beat() {
    use crate::modes::{Model, pos};
    let seven = ["C"; 7].map(|n| format!("{n}:416t7")).join(" ");
    let five = ["D"; 5].map(|n| format!("{n}:416t5")).join(" ");
    let text = format!("Song\n120bpm 4/4 #C\n\nVS 1\n| << C ; m{{ {seven} E:44 {five} F:44 }} >> |\n");
    let engraved = engrave(&text, 1, Room::FULL).expect("it engraves");
    let ticks: Vec<i32> = engraved.geometry.of_kind("note").map(|a| a.num("tick") as i32).collect();
    let sevenths = (0..7).map(|n| n * 480 / 7);
    assert_eq!(
        ticks,
        sevenths
            .chain([480])
            .chain((0..5).map(|n| 960 + n * 96))
            .chain([1440])
            .collect::<Vec<_>>()
    );
    // Each is found again as the note it is.
    let model = Model::read(&text).expect("it reads");
    let starts = model.score.bars[0].starts();
    assert_eq!(
        ticks.iter().map(|tick| pos(&model.score, 1, *tick).tick).collect::<Vec<_>>(),
        starts
    );
}
