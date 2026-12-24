//! A person's marks on the engraved page: put down, placed again on another
//! engraving, rubbed out.

use annotations::{AnnotationAction, Annotations, Colour, Kind};
use chart::ChartPage;
use tempo_map::TempoMap;

use crate::engraving::{Engraved, Room, engrave};
use crate::ink::{Nib, Pen, mark, path, placed, under};

const SONG: &str = "Marks\n120bpm 4/4 #G\n\nVS 4\nG | D | Em | C\n\nCH 4\nC | D | G | G\n";

fn on(text: &str, room: Room) -> (Engraved, ChartPage) {
    (
        engrave(text, 1, room).expect("engraves"),
        chart_editing::page_of(text, &TempoMap::default(), "x").expect("a page"),
    )
}

fn drawn(marks: &Annotations, pen: Pen, line: &[(f64, f64)], words: Option<&str>, (engraved, page): &(Engraved, ChartPage)) -> Annotations {
    let mark = mark(page, &engraved.geometry, pen, line, words).expect("a mark");
    marks.apply(&AnnotationAction::Draw { mark }).expect("drawn").annotations
}

fn bar((engraved, _): &(Engraved, ChartPage), number: u32) -> tool::Rect {
    engraved.geometry.get(&format!("bar:{number}")).expect("the bar").rect
}

#[test]
fn a_mark_stays_on_its_music_on_another_page_and_after_an_edit() {
    let full = on(SONG, Room::FULL);
    let six = bar(&full, 6);
    let line = [(six.x + six.w * 0.25, six.y), (six.x + six.w * 0.75, six.y + six.h)];
    let marks = drawn(&Annotations::default(), Pen::default(), &line, None, &full);
    let here = &placed(&marks, &full.1, &full.0.geometry)[0];
    for (at, was) in here.points.iter().zip(line) {
        assert!((at.0 - was.0).abs() < 0.01 && (at.1 - was.1).abs() < 0.01, "where it was drawn");
    }
    // On a phone, and with two bars more in the verse: still the chorus's second bar.
    let longer = SONG.replace("VS 4\nG | D | Em | C\n", "VS 6\nG | D | Em | C | D | D\n");
    for (there, number) in [(on(SONG, Room::Reflow { width: 390.0 }), 6), (on(&longer, Room::FULL), 8)] {
        let its = bar(&there, number);
        let first = placed(&marks, &there.1, &there.0.geometry)[0].points[0];
        assert!(
            (first.0 - (its.x + its.w * 0.25)).abs() < 0.1 && (first.1 - its.y).abs() < 0.1,
            "bar {number}: {first:?} {its:?}"
        );
    }
    // Its section gone, it isn't drawn, and isn't lost.
    let without = on("Marks\n120bpm 4/4 #G\n\nVS 4\nG | D | Em | C\n", Room::FULL);
    assert!(placed(&marks, &without.1, &without.0.geometry).is_empty() && marks.marks().len() == 1);
}

#[test]
fn an_eraser_takes_the_mark_its_on_and_no_other() {
    let page = on(SONG, Room::FULL);
    let (one, three) = (bar(&page, 1), bar(&page, 3));
    let across = |bar: &tool::Rect| [(bar.x + 5.0, bar.y + 10.0), (bar.x + bar.w - 5.0, bar.y + 10.0)];
    let marks = drawn(&Annotations::default(), Pen::default(), &across(&one), None, &page);
    let marks = drawn(
        &marks,
        Pen {
            nib: Nib::Highlighter,
            colour: Colour::Orange,
        },
        &across(&three),
        None,
        &page,
    );
    let marks = drawn(
        &marks,
        Pen {
            nib: Nib::Words,
            colour: Colour::Blue,
        },
        &[(three.x, three.y + 90.0)],
        Some(" breathe "),
        &page,
    );
    let here = placed(&marks, &page.1, &page.0.geometry);
    assert_eq!(
        under(&here, (one.x + one.w / 2.0, one.y + 12.0)),
        Some(here[0].id),
        "between its two points"
    );
    assert_eq!(under(&here, (three.x + 20.0, three.y + 12.0)), Some(here[1].id));
    assert_eq!(under(&here, (three.x + 20.0, three.y + 88.0)), Some(here[2].id), "on its words");
    assert_eq!(under(&here, (one.x + 20.0, one.y + 60.0)), None);
    assert!(here[1].wide && here[2].words.as_deref() == Some("breathe"));
    assert_eq!(
        marks
            .marks()
            .iter()
            .map(|mark| mark.id)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        3,
        "each its own id"
    );
}

#[test]
fn a_long_line_is_thinned_and_a_tap_is_a_dot() {
    let page = on(SONG, Room::FULL);
    let one = bar(&page, 1);
    let line: Vec<(f64, f64)> = (0..20_000).map(|n| (one.x + f64::from(n) * 0.5, one.y)).collect();
    let made = mark(&page.1, &page.0.geometry, Pen::default(), &line, None).expect("a mark");
    let Kind::Ink { points } = &made.kind else { panic!("ink") };
    assert!(points.len() <= annotations::MOST_POINTS, "{}", points.len());
    assert_eq!(mark(&page.1, &page.0.geometry, Pen::default(), &[], None), None);
    assert_eq!(path(&[(3.0, 4.0)]), "M3.0 4.0L3.1 4.0", "a dot has a length, or it isn't drawn");
}
