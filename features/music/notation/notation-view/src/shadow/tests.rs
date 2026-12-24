use keyflow_lang::edit::{InputState, Mode, Put, TICKS_PER_WHOLE, Target};

use super::*;
use crate::engraving::{Room, engrave};
use crate::gesture;

/// A quarter.
const BEAT: u32 = TICKS_PER_WHOLE / 4;
const EMPTY: &str = "New Chart\n#C 120bpm 4/4\n\nVS 4\nr1\nr1\nr1\nr1\n";

fn entering(value: Value) -> Input {
    Input {
        state: InputState {
            mode: Mode::NoteName,
            duration: Duration::new(value),
            ..InputState::default()
        },
        typed: String::new(),
    }
}

/// A chart engraved and read for input, and its bar `n`'s box.
struct Page {
    geometry: Geometry,
    model: Model,
}

impl Page {
    fn of(text: &str) -> Page {
        Page {
            geometry: engrave(text, 1, Room::FULL).expect("engraves").geometry,
            model: Model::read(text).expect("reads"),
        }
    }

    fn bar(&self, n: u32) -> Rect {
        self.geometry.get(&format!("bar:{n}")).expect("a bar").rect
    }

    /// `across` the bar (0 to 1), on staff line `line`.
    fn point(&self, n: u32, across: f64, line: i32) -> Point {
        let r = self.bar(n);
        Point {
            x: r.x + across * r.w,
            y: r.y + f64::from(line) * r.h / 8.0,
        }
    }

    /// The chart after a click at `at`.
    fn clicked(&self, input: &mut Input, at: Point, how: Put) -> Page {
        let shadow = under(&self.geometry, &self.model, input, at).expect("a note there");
        let step = modes::put(&self.model, input, shadow.at, shadow.step, how);
        assert_eq!(step.said, None);
        *input = step.input;
        let Some(chart::ChartAction::SetChartText { text }) = step.action else {
            panic!("nothing written")
        };
        Page::of(&text)
    }
}

#[test]
fn a_note_is_engraved_on_the_line_its_shadow_was_on() {
    for (line, value) in [
        (-4, Value::Quarter),
        (-1, Value::Eighth),
        (0, Value::Quarter),
        (3, Value::Half),
        (4, Value::Quarter),
        (7, Value::Eighth),
        (12, Value::Quarter),
    ] {
        let page = Page::of(EMPTY);
        let mut input = entering(value);
        let at = page.point(2, 0.55, line);
        let shadow = under(&page.geometry, &page.model, &input, at).expect("a shadow");
        assert_eq!((shadow.at.bar, shadow.line), (1, line));
        let after = page.clicked(&mut input, at, Put::Add);
        let (bar, tick) = modes::place(shadow.at);
        let ids = gesture::written_at(&after.geometry, bar, f64::from(tick));
        let head = ids
            .iter()
            .filter_map(|id| after.geometry.get(id))
            .find(|a| a.kind == "note")
            .unwrap_or_else(|| panic!("line {line}: no note at {bar}.{tick}, {ids:?}"));
        // The shadow over what was engraved: the pointer still on its line.
        let again = under(
            &after.geometry,
            &after.model,
            &input,
            Point {
                x: head.rect.x,
                y: after.point(2, 0.0, line).y,
            },
        )
        .expect("a shadow");
        assert_eq!((again.at, again.line), (shadow.at, line));
        let space = again.space;
        // The note's box has its ledger lines in it, out past the head.
        assert!(
            (again.x - head.rect.x).abs() < 0.7 * space,
            "line {line}: the shadow at {}, the note at {:?}",
            again.x,
            head.rect
        );
        let y = again.top + f64::from(line) / 2.0 * space;
        assert!(
            y > head.rect.y - 0.6 * space && y < head.rect.y + head.rect.h + 0.6 * space,
            "line {line}: the shadow at {y}, the note at {:?}",
            head.rect
        );
    }
}

#[test]
fn an_empty_bar_takes_a_note_on_each_beat_and_a_shorter_one_between() {
    let page = Page::of(EMPTY);
    let ticks = |value| {
        let input = entering(value);
        let mut seen: Vec<u32> = (0..200)
            .filter_map(|n| under(&page.geometry, &page.model, &input, page.point(1, f64::from(n) / 200.0, 4)))
            .map(|s| s.at.tick)
            .collect();
        seen.dedup();
        seen
    };
    assert_eq!(ticks(Value::Whole), [0]);
    assert_eq!(ticks(Value::Quarter), [0, 1, 2, 3].map(|beat| beat * BEAT));
    assert_eq!(ticks(Value::Eighth), [0, 1, 2, 3, 4, 5, 6, 7].map(|half| half * BEAT / 2));
}

#[test]
fn clicks_across_a_bar_write_its_notes_and_a_second_on_one_makes_a_chord() {
    let mut page = Page::of(EMPTY);
    let mut input = entering(Value::Quarter);
    for tick in [0, 2 * BEAT] {
        // Where the beat is now: the engraving moves as notes are written.
        let bar = page.bar(1);
        let x = places(
            &page.geometry,
            &page.model.score,
            page.geometry.get("bar:1").expect("a bar"),
            4 * BEAT,
            BEAT,
        )
        .into_iter()
        .find(|(t, _)| *t == tick)
        .expect("a place")
        .1;
        page = page.clicked(&mut input, Point { x, y: bar.y }, Put::Add);
    }
    assert_eq!(input.state.target, Target::Notes);
    let events = |page: &Page| {
        page.model.score.bars[0]
            .events
            .iter()
            .map(|e| (e.duration.ticks(), e.pitch().map(Pitch::name)))
            .collect::<Vec<_>>()
    };
    let written = events(&page);
    assert_eq!(written[0], (BEAT, Some("A3".to_owned())), "the top line in bass clef: {written:?}");
    let slot = page.geometry.get("beat:1.0").expect("the first beat").rect;
    let line = page.point(1, 0.0, 2).y;
    page = page.clicked(&mut input, Point { x: slot.x, y: line }, Put::Add);
    assert!(page.model.score.bars[0].events[0].above[0].is_some(), "a chord of two");
}

#[test]
fn nothing_is_offered_away_from_the_staff() {
    let page = Page::of(EMPTY);
    let input = entering(Value::Quarter);
    let bar = page.bar(1);
    for at in [
        Point {
            x: bar.x + 5.0,
            y: bar.y - 3.0 * bar.h,
        },
        Point {
            x: bar.x - bar.h,
            y: bar.y,
        },
    ] {
        assert_eq!(under(&page.geometry, &page.model, &input, at), None);
    }
}

#[test]
fn the_note_is_drawn_as_it_will_be_with_its_sign_ledger_lines_and_dots() {
    let page = Page::of(EMPTY);
    let mut input = entering(Value::Quarter);
    let ink = |input: &Input, line| {
        under(&page.geometry, &page.model, input, page.point(1, 0.5, line))
            .and_then(|s| s.ink())
            .expect("ink")
    };
    let plain = ink(&input, 2);
    assert_eq!(plain.shapes.len(), 2, "a head and a stem");
    let space = page.bar(1).h / 4.0;
    assert!(
        (plain.rect.h - 4.0 * space).abs() < 0.3 * space,
        "3.5 spaces of stem and half a head: {:?}",
        plain.rect
    );
    assert_eq!(ink(&input, -4).shapes.len(), 4, "two ledger lines");
    assert_eq!(ink(&input, -5).shapes.len(), 4, "over the second line");
    input.state.accidental = Some(1);
    input.state.duration.dots = 1;
    assert_eq!(ink(&input, 2).shapes.len(), 4, "a sharp and a dot");
    input.state.rest = true;
    assert_eq!(ink(&input, 2).shapes.len(), 2, "a rest and its dot, no sign");
}

/// Notes high over a chart that names no clef leave it in the one its page
/// showed, named from then on.
#[test]
fn a_high_note_entered_keeps_the_page_in_its_clef() {
    let mut input = entering(Value::Quarter);
    let page = Page::of(EMPTY);
    let page = page.clicked(&mut input, page.point(2, 0.0, -4), Put::Add);
    assert!(page.model.text.contains("#C 120bpm 4/4 bass"), "{}", page.model.text);
    assert_eq!(page.model.chart.clef(), chord_chart::chart::ChartClef::Bass);
    // Low ones need no word.
    let page = Page::of(EMPTY);
    let page = page.clicked(&mut input, page.point(2, 0.0, 4), Put::Add);
    assert!(page.model.text.contains("#C 120bpm 4/4\n"), "{}", page.model.text);
}
