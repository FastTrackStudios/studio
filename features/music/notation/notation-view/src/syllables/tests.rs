use std::rc::Rc;

use chart::{ChartAction, ChartViewAction, TICKS_PER_WHOLE};
use tool::{Point, Rect};

use super::*;
use crate::modes::Model;
use crate::tools;

const BEAT: u32 = TICKS_PER_WHOLE / 4;
/// Bar 1 has a melody (its last note tied into bar 2), bars 2 to 4 none.
const SONG: &str = "Song\n#C 120bpm 4/4\n\nVS 2\n<< C ; m{ C:44 D:48 E:48 F:42 } >>\nF\n\nCH 2\nG\nC\n";

/// A chart and what is done to it, each edit written and read again.
struct Sheet {
    text: String,
    context: Context,
    edits: usize,
}

impl Sheet {
    fn new(text: &str) -> Sheet {
        let mut sheet = Sheet {
            text: text.to_owned(),
            context: Context::default(),
            edits: 0,
        };
        sheet.read();
        sheet
    }

    fn read(&mut self) {
        let tempo = tempo_map::TempoMap::constant(
            120.0,
            tempo_map::TimeSignature {
                numerator: 4,
                denominator: 4,
            },
        );
        self.context.page = chart_editing::page_of(&self.text, &tempo, "Song").unwrap();
        self.context.model = Some(Rc::new(Model::read(&self.text).unwrap()));
    }

    fn done(&mut self, edit: Option<ChartAction>) {
        if let Some(edit) = edit {
            self.context.page.check(&edit).unwrap();
            self.text = chart_editing::edit_text(&self.text, &edit).unwrap();
            self.edits += 1;
            self.read();
        }
    }

    fn keys(&mut self, keys: &str) -> &mut Sheet {
        for key in keys.chars() {
            self.key(&key.to_string());
        }
        self
    }

    fn key(&mut self, key: &str) -> &mut Sheet {
        let edit = tools::typed(&mut self.context, key);
        self.done(edit);
        self
    }

    fn run(&mut self, action: ChartViewAction) -> &mut Sheet {
        let edit = tools::run(&mut self.context, action);
        self.done(edit);
        self
    }

    fn at(&mut self, bar: u32, beat: u32) -> &mut Sheet {
        self.context.editing = Editing {
            selected: Selected::Beat { bar, beat },
            typing: None,
        };
        self.run(ChartViewAction::TypeWords)
    }

    fn field(&self) -> Option<(u32, u32, u32, &str)> {
        field(&self.context.editing).map(|(spot, typing)| (spot.bar, spot.at, spot.verse, typing.text.as_str()))
    }

    /// The first section's lanes.
    fn words(&self) -> &str {
        let from = self.text.find("[lyrics").unwrap_or(self.text.len());
        self.text[from..].split("\n\n").next().unwrap()
    }
}

#[test]
fn space_goes_along_the_notes_then_the_beats() {
    let mut sheet = Sheet::new(SONG);
    sheet.at(1, 1).keys("Si-lent night ");
    // The quarter, the two eighths, then the half on beat 3.
    assert_eq!(sheet.field(), Some((1, BEAT * 2, 1, "")));
    sheet.keys("ho-ly ").key("Enter");
    assert_eq!(sheet.words(), "[lyrics lrc]\n@1 Si- @1:2 lent @1:2.5 night @1:3 ho- @2 ly");
    assert_eq!(sheet.edits, 5, "a step to undo each");
    assert_eq!(
        sheet.context.editing,
        Editing {
            selected: Selected::Beat { bar: 2, beat: 2 },
            typing: None
        }
    );
}

#[test]
fn the_field_over_the_page_has_one_caret() {
    let mut sheet = Sheet::new(SONG);
    sheet.at(1, 1).keys("Si");
    assert_eq!(
        tools::typed_of(&sheet.context.editing, &sheet.context.input).as_deref(),
        Some("Si▏")
    );
}

#[test]
fn a_hold_goes_over_the_next_note() {
    let mut sheet = Sheet::new(SONG);
    sheet.at(2, 1).keys("night__all ");
    assert_eq!(sheet.words(), "[lyrics lrc]\n@2 night @2:2 _ @2:3 all");
    // Typed over, the word is there instead.
    let mut sheet = Sheet::new(SONG);
    sheet.at(2, 1).keys("night_all ");
    assert_eq!(sheet.words(), "[lyrics lrc]\n@2 night @2:2 all");
    // A word already there stays.
    sheet.at(2, 1).keys("_").key("Escape");
    assert_eq!(sheet.words(), "[lyrics lrc]\n@2 night @2:2 all");
}

#[test]
fn back_half_a_beat_and_through_the_word() {
    let mut sheet = Sheet::new(SONG);
    sheet.at(2, 1).keys("a;b;");
    assert_eq!(
        (sheet.words(), sheet.field()),
        ("[lyrics lrc]\n@2 a @2:1.5 b", Some((2, BEAT, 1, "")))
    );
    sheet.key("Backspace");
    assert_eq!(sheet.field(), Some((2, BEAT / 2, 1, "b")), "back in an empty field");
    // The word picked, the caret before it, then the syllable before.
    sheet.key("ArrowLeft").keys("x");
    assert_eq!(sheet.field(), Some((2, BEAT / 2, 1, "xb")));
    sheet.key("ArrowLeft").key("ArrowLeft");
    assert_eq!(
        (sheet.words(), sheet.field()),
        ("[lyrics lrc]\n@2 a @2:1.5 xb", Some((2, 0, 1, "a")))
    );
    sheet.key(BACK);
    assert_eq!(sheet.field(), Some((1, BEAT * 2, 1, "")), "the last note of the bar before");
}

#[test]
fn an_emptied_field_takes_its_syllable_away_and_no_other() {
    let mut sheet = Sheet::new(SONG);
    sheet.at(2, 1).keys("one two three ").key("Escape");
    sheet.at(2, 2);
    assert_eq!(sheet.field(), Some((2, BEAT, 1, "two")), "what is there is in the field");
    sheet.key("Backspace").key("Backspace").key("Backspace").key("Enter");
    assert_eq!(sheet.words(), "[lyrics lrc]\n@2 one @2:3 three");
    // Escape keeps what's typed, and is out of the field.
    sheet.at(2, 1).keys("x").key("Escape");
    assert_eq!((sheet.words(), sheet.field()), ("[lyrics lrc]\n@2 onex @2:3 three", None));
}

#[test]
fn down_is_the_next_verse_under_the_same_note() {
    let mut sheet = Sheet::new(SONG);
    sheet.at(2, 1).keys("First").key("ArrowDown");
    assert_eq!(sheet.field(), Some((2, 0, 2, "")));
    sheet.keys("Then").key("ArrowUp");
    assert_eq!(sheet.words(), "[lyrics lrc]\n@2 First\n[lyrics 2]\n@2 Then");
    assert_eq!(sheet.field(), Some((2, 0, 1, "First")));
    // No third without a second: it says so and keeps what is typed.
    sheet.key("Escape").at(3, 1).key("ArrowDown").keys("x ");
    assert_eq!(sheet.field(), Some((3, 0, 2, "x")));
    assert!(sheet.context.said.is_some());
}

#[test]
fn pasted_words_are_laid_along_the_notes() {
    let mut sheet = Sheet::new(SONG);
    sheet
        .at(1, 1)
        .key(&format!("{PASTED}[Verse 1]\nSi-lent night,\n\nHo - ly night__ all\u{2011}right"));
    assert_eq!(
        sheet.words(),
        "[lyrics lrc]\n@1 Si- @1:2 lent @1:2.5 night,\n@1:3 Ho- @2 ly @2:2 night @2:3 _ @2:4 _"
    );
    assert!(sheet.text.ends_with("[lyrics lrc]\n@1 all- @1:2 right\n"), "{}", sheet.text);
    assert_eq!((sheet.edits, sheet.field()), (1, Some((3, BEAT * 2, 1, ""))));
    // One word is only typed.
    sheet.key(&format!("{PASTED}one"));
    assert_eq!((sheet.edits, sheet.field()), (1, Some((3, BEAT * 2, 1, "one"))));
    // More than the chart has room for.
    sheet.key("Escape").at(4, 3).key(&format!("{PASTED}a b c d"));
    assert_eq!(sheet.context.said.as_deref(), Some("The last 2 syllables didn't fit"));
    assert_eq!(sheet.field(), None);
}

/// The words of bar 2 drawn in a row, 50 pixels each.
fn drawn(sheet: &mut Sheet) {
    let mut seen = 0.0;
    let bar = sheet.context.page.bar(2).unwrap().clone();
    let words = bar.sung.iter().filter(|sung| !is_hold(&sung.word)).map(|sung| {
        seen += 50.0;
        Word {
            bar: 2,
            beat: f64::from(sung.at) / f64::from(BEAT),
            line: sung.verse as usize - 1,
            held: false,
            rect: Rect {
                x: seen,
                y: 100.0,
                w: 40.0,
                h: 12.0,
            },
        }
    });
    sheet.context.words = words.collect();
}

fn on(n: u32) -> Point {
    Point {
        x: 50.0 * f64::from(n) + 20.0,
        y: 106.0,
    }
}

#[test]
fn a_word_pressed_is_selected_pressed_again_typed_and_deleted_alone() {
    let mut sheet = Sheet::new(&SONG.replace("F\n\n", "F\n[lyrics lrc]\n@2 First I went @2:3 a- @2:4 way\n\n"));
    drawn(&mut sheet);
    assert!(!press(&mut sheet.context, Point { x: 20.0, y: 20.0 }, 1));
    assert!(press(&mut sheet.context, on(2), 1));
    assert_eq!(
        (sheet.context.editing.clone(), selected_rect(&sheet.context).map(|r| r.x)),
        (Editing::default(), Some(100.0))
    );
    assert!(press(&mut sheet.context, on(2), 1));
    assert_eq!(sheet.field(), Some((2, 0, 1, "I")));
    sheet.keys("t").key("Enter");
    assert!(sheet.words().contains("@2 First It went @2:3 a- @2:4 way"), "{}", sheet.words());
    // Delete, and Ctrl+Delete, take the word alone.
    for (n, action, left) in [
        (3, ChartViewAction::ChartDelete, "@2 First It @2:3 a- @2:4 way"),
        (4, ChartViewAction::ChartRemoveBar, "@2 First It @2:3 a-"),
    ] {
        drawn(&mut sheet);
        press(&mut sheet.context, on(if n == 4 { 4 } else { n }), 1);
        sheet.run(action);
        assert!(sheet.words().ends_with(left), "{}", sheet.words());
        assert_eq!(sheet.context.page.bars().count(), 4, "no bar goes");
    }
    // Nothing is selected then: Delete again does nothing.
    let text = sheet.text.clone();
    sheet.run(ChartViewAction::ChartDelete);
    assert_eq!(sheet.text, text);
    // The arrows go from word to word, Enter opens one.
    drawn(&mut sheet);
    press(&mut sheet.context, on(1), 1);
    sheet
        .run(ChartViewAction::StepChart { by: 1 })
        .run(ChartViewAction::StepChart { by: 1 })
        .run(ChartViewAction::RenameSection);
    assert_eq!(sheet.field(), Some((2, BEAT * 2, 1, "a-")));
}

#[test]
fn what_is_typed_is_written_before_anything_else_is_done() {
    let mut sheet = Sheet::new(SONG);
    sheet.at(2, 1).keys("kept").run(ChartViewAction::StepChartBar { by: 1 });
    assert_eq!((sheet.words(), sheet.field()), ("[lyrics lrc]\n@2 kept", None));
    sheet.at(2, 2).keys("too");
    let left = leave(&mut sheet.context);
    sheet.done(left);
    assert_eq!(sheet.words(), "[lyrics lrc]\n@2 kept @2:2 too");
}

#[test]
fn a_bar_s_words_are_opened_and_the_rest_of_them_kept() {
    let words = "[lyrics lrc]\n@2 Fold the @2:3 pa- @2:4 per";
    let mut sheet = Sheet::new(&SONG.replace("F\n\n", &format!("F\n{words}\n\n")));
    sheet.at(2, 2).keys("a new line").key("Enter");
    assert!(
        sheet.words().starts_with("[lyrics lrc]\n@2 Fold the @2:2 a @2:3 new @2:4 line"),
        "{}",
        sheet.words()
    );
    // A bar selected: its first word, never an empty field over them all.
    let mut sheet = Sheet::new(&SONG.replace("F\n\n", &format!("F\n{words}\n\n")));
    sheet.context.editing = Editing {
        selected: Selected::Bar(2),
        typing: None,
    };
    sheet.run(ChartViewAction::TypeWords);
    assert_eq!(sheet.field(), Some((2, 0, 1, "Fold the")));
    sheet.key("Enter");
    assert_eq!((sheet.words(), sheet.edits), (words, 0));
}

#[test]
fn in_six_eight_the_words_go_by_the_dotted_beat() {
    let mut sheet = Sheet::new("Song\n#C 80bpm 6/8\n\nVS 2\nC\nF\n");
    sheet.at(1, 1).keys("one two three;four ").key("Escape");
    assert_eq!(sheet.words(), "[lyrics lrc]\n@1 one @1:4 two @2 three @2:2 four\n");
    // The caret of the second eighth stands on the second dotted beat.
    sheet.at(1, 2);
    assert_eq!(sheet.field(), Some((1, BEAT * 3 / 2, 1, "two")));
}
