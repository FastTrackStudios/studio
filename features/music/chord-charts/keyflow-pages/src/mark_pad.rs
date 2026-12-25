//! The marks by thumb: what goes on the bar, the beat or the notes selected,
//! in pages swiped along, what's used most on the first. The rest is found by
//! name in the palette.

use chart::{Articulation, Barline, Feel, Gradual, Navigation, NoteMark, Starts, Swell};
use dioxus::prelude::*;

use crate::actions::{Action, Mark};
use crate::palette::{Face, sections};
use crate::state::Keyflow;
use crate::touch_bar::{Key, SIDE, TOLD_SIDEWAYS};

/// Keys in a row, and rows in a page.
const ACROSS: usize = 7;
const DOWN: usize = 3;
/// How much of the next page shows at a page's side, pixels: there is more.
const PEEKS: f64 = 14.0;
/// How wide a mark's key is on a phone's side, as it is upright.
const WIDE: f64 = 53.0;

/// A dynamic's mark by its name.
fn dynamic(level: &str) -> Action {
    let n = chart::DYNAMICS.iter().position(|had| *had == level).unwrap_or_default();
    Action::Mark(Mark::Dynamic(n as u8))
}

/// The pages, a page's rows one after another.
fn pages() -> [[Action; ACROSS * DOWN]; 3] {
    use Action::{Articulate, GraceNote, Mark as Put, NoteMark as Note, Slur, Tenuto, Tie};
    [
        [
            // Loud and soft.
            dynamic("p"),
            dynamic("mp"),
            dynamic("mf"),
            dynamic("f"),
            dynamic("ff"),
            Put(Mark::Hairpin(Swell::Crescendo)),
            Put(Mark::Hairpin(Swell::Diminuendo)),
            // On a note or a chord.
            Articulate(Articulation::Accent),
            Articulate(Articulation::Staccato),
            Tenuto,
            Articulate(Articulation::Marcato),
            Articulate(Articulation::Fermata),
            Slur,
            Tie,
            // The way through.
            Put(Mark::RepeatStart),
            Put(Mark::RepeatEnd(2)),
            Put(Mark::Ending(1)),
            Put(Mark::Ending(2)),
            Put(Mark::RepeatBar),
            Action::Cue,
            Action::KeyChange,
        ],
        [
            Put(Mark::Sign(Navigation::Segno)),
            Put(Mark::Sign(Navigation::Coda)),
            Put(Mark::Sign(Navigation::ToCoda)),
            Put(Mark::Sign(Navigation::DalSegno)),
            Put(Mark::Sign(Navigation::DalSegnoAlCoda)),
            Put(Mark::Sign(Navigation::DaCapo)),
            Put(Mark::Sign(Navigation::Fine)),
            Articulate(Articulation::Stop),
            Note(NoteMark::Staccatissimo),
            Note(NoteMark::Fall),
            Note(NoteMark::Tremolo),
            Note(NoteMark::Ghost),
            Note(NoteMark::Cross),
            GraceNote,
            Put(Mark::Tempo),
            Put(Mark::Gradual(Gradual::Rit)),
            Put(Mark::Gradual(Gradual::Accel)),
            Put(Mark::ATempo),
            Put(Mark::Feel(Feel::Swing)),
            Put(Mark::Feel(Feel::Straight)),
            Put(Mark::RepeatEnd(3)),
        ],
        [
            Put(Mark::Meter(2, 4)),
            Put(Mark::Meter(3, 4)),
            Put(Mark::Meter(4, 4)),
            Put(Mark::Meter(5, 4)),
            Put(Mark::Meter(6, 8)),
            Put(Mark::Meter(7, 8)),
            Put(Mark::Meter(12, 8)),
            Put(Mark::Barline(Barline::Double)),
            Put(Mark::Barline(Barline::Final)),
            Put(Mark::Break(Starts::Line)),
            Put(Mark::Break(Starts::Page)),
            Put(Mark::RepeatBars(2)),
            Action::LongRest,
            Action::Frets,
            dynamic("ppp"),
            dynamic("pp"),
            dynamic("fff"),
            dynamic("sfz"),
            Note(NoteMark::Flam),
            Note(NoteMark::Drag),
            Note(NoteMark::LetRing),
        ],
    ]
}

/// What a key says, when the palette's cell says it longer.
fn said(action: Action) -> Option<&'static str> {
    Some(match action {
        Action::Mark(Mark::Sign(Navigation::ToCoda)) => "To Coda",
        Action::Mark(Mark::Sign(Navigation::Segno)) => "Segno",
        Action::Mark(Mark::Sign(Navigation::Coda)) => "Coda",
        Action::Mark(Mark::Sign(Navigation::DalSegnoAlCoda)) => "DS/C",
        Action::Mark(Mark::Break(Starts::Line)) => "Line",
        Action::Mark(Mark::Break(Starts::Page)) => "Page",
        Action::Mark(Mark::RepeatEnd(3)) => ":|\u{d7}3",
        Action::Mark(Mark::ATempo) => "a tem.",
        Action::Mark(Mark::Feel(Feel::Straight)) => "Even",
        Action::LongRest => "Rests",
        Action::Articulate(Articulation::Staccato) => "\u{2022}",
        _ => return None,
    })
}

/// The mark that erasing takes off what's selected: the first there is of
/// the ones that go when pressed again, as the pad has them.
fn to_take(page: &notation_view::PageState, marks: &[chart::BarMark]) -> Option<Action> {
    let on_the_pad = pages().into_iter().flatten();
    on_the_pad
        .chain(Mark::all().into_iter().map(Action::Mark))
        .find(|action| crate::palette::lit(*action, page, marks))
}

impl Keyflow {
    /// A mark erased: the one selected, else one of those on what's
    /// selected. Never the music under it.
    pub(crate) fn take_mark(self) {
        let page = self.page.peek().clone();
        if page.marked.is_some() {
            self.touch_does(chart::ChartViewAction::ChartDelete);
            return;
        }
        let marks = crate::palette::marks_selected(&self.chart.peek().text, &page);
        let mut said = self.said;
        match to_take(&page, &marks) {
            Some(mark) => self.run(mark),
            None => said.set(Some("No mark here".to_owned())),
        }
    }
}

/// The marks, in the keys' place.
#[component]
pub(crate) fn MarkPad() -> Element {
    let keyflow: Keyflow = use_context();
    let page = keyflow.page.read().clone();
    let marks = crate::palette::marks_selected(&keyflow.chart.read().text, &page);
    let tempo = keyflow.last_page.read().bars().find_map(|bar| bar.tempo).unwrap_or(120.0).round() as u32;
    let cells = use_memo(use_reactive!(|tempo| sections(None, false, tempo, &[])
        .into_iter()
        .flat_map(|section| section.cells)
        .collect::<Vec<_>>()));
    let cells = cells.read();
    let key = |action: Action| {
        let lit = crate::palette::lit(action, &page, &marks);
        let cell = cells.iter().find(|cell| cell.action == action);
        let (says, glyph) = match (said(action), cell.map(|cell| &cell.face)) {
            (Some(says), _) => (says.to_owned(), None),
            (_, Some(Face::Glyph(glyph))) => (action.label(), Some(*glyph)),
            (_, Some(Face::Text(words))) => (words.clone(), None),
            _ => (action.label(), None),
        };
        rsx! {
            Key { key: "{action.id()}", mark: action.id(), says, glyph, lit, onpress: move |()| keyflow.run(action) }
        }
    };
    let sideways = keyflow.sideways();
    // On its side, one row beside what's told, scrolled along: as tall as the
    // other modes' keys, and the modes under it.
    let (across, down) = if sideways { (ACROSS * DOWN, 1) } else { (ACROSS, DOWN) };
    let tall = SIDE * down as f64;
    let (flex, page_wide, snaps) = if sideways {
        let moves = SIDE * (5.0 + TOLD_SIDEWAYS) + 1.0;
        (format!("1 1 calc(100% - {moves}px)"), format!("{}px", WIDE * across as f64), "none")
    } else {
        ("1 1 100%".to_owned(), format!("calc(100% - {PEEKS}px)"), "x mandatory")
    };
    rsx! {
        div {
            "data-touch-marks": "",
            class: "kf-marks",
            style: "flex:{flex}; min-width:0; box-sizing:border-box; height:{tall}px; display:flex; overflow-x:auto; overflow-y:hidden; scroll-snap-type:{snaps}; touch-action:pan-x; scrollbar-width:none; overscroll-behavior-x:contain;",
            for (n, keys) in pages().into_iter().enumerate() {
                div { key: "{n}", style: "flex:0 0 {page_wide}; height:{tall}px; scroll-snap-align:start; display:grid; grid-template-columns:repeat({across}, minmax(0, 1fr)); grid-auto-rows:{SIDE}px;",
                    for action in keys {
                        {key(action)}
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mark_is_there_once_and_drawn_as_the_palette_draws_it() {
        let cells: Vec<_> = sections(None, false, 120, &[])
            .into_iter()
            .flat_map(|section| section.cells)
            .collect();
        let all: Vec<Action> = pages().into_iter().flatten().collect();
        for (n, action) in all.iter().enumerate() {
            assert!(cells.iter().any(|cell| cell.action == *action), "{action:?} is in the palette too");
            assert!(!all[..n].contains(action), "{action:?} once");
        }
    }

    #[test]
    fn the_first_page_is_what_a_chart_is_marked_with_most() {
        let first = pages()[0];
        for action in [
            dynamic("mf"),
            Action::Articulate(Articulation::Accent),
            Action::Slur,
            Action::Mark(Mark::RepeatStart),
            Action::Mark(Mark::Ending(1)),
        ] {
            assert!(first.contains(&action), "{action:?}");
        }
        assert_ne!(dynamic("mf"), dynamic("f"));
    }
}
