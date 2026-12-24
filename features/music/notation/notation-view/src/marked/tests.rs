//! Marks pressed on an engraved page, taken off and typed again: the chart's
//! text after each is the text before with that mark changed and no more.

use std::cell::RefCell;
use std::rc::Rc;

use tempo_map::{TempoMap, TimeSignature};
use tool::{Button, Input, Out, Tool};

use super::*;
use crate::engraving::{Room, engrave};
use crate::tools::{ChartTool, Shared};

const SONG: &str = "Try\n#C 120bpm 4/4\n\nVS 8\ndyn mf\nhairpin < 1..+1:2\n\"Tracks only\" ^\"Lift\" C | F | G | C\n@drums \"Fill\"\n->96 C | >F_4 F_4 F_2 | T3/4 G | bEb T4/4 C\n";

struct Try {
    text: String,
    geometry: Geometry,
    context: Shared,
    tool: ChartTool,
}

impl Try {
    fn new(text: &str) -> Try {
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
        let context: Shared = Rc::new(RefCell::new(Context {
            page,
            model: Some(Rc::new(Model::read(text).expect("reads"))),
            ..Context::default()
        }));
        let geometry = engrave(text, 1, Room::FULL).expect("engraves").geometry.clone();
        Try {
            text: text.into(),
            geometry,
            tool: ChartTool::new(context.clone()),
            context,
        }
    }

    /// The middle of what draws the mark of `kind` in `bar` pressed.
    fn press(&mut self, kind: &str, bar: u32, clicks: u32) -> &mut Try {
        let found = self
            .geometry
            .of_kind(kind)
            .find(|a| a.num("bar") as u32 == bar)
            .unwrap_or_else(|| panic!("no {kind} in bar {bar}"));
        let at = Point {
            x: found.rect.x + found.rect.w / 2.0,
            y: found.rect.y + found.rect.h / 2.0,
        };
        let anchors = self.geometry.at(at).into_iter().map(|a| a.id.to_string()).collect();
        self.tool.input(
            &self.geometry,
            &Input::Press {
                at,
                mark: None,
                anchors,
                held: tool::Held::default(),
                button: Button::Left,
                clicks: clicks as _,
            },
        );
        self
    }

    fn key(&mut self, name: &str, shift: bool) -> Option<ChartAction> {
        let held = tool::Held {
            shift,
            ..tool::Held::default()
        };
        match self.tool.input(&self.geometry, &Input::Key { name: name.into(), held }) {
            Out::Commit(mut actions) => actions.pop(),
            _ => None,
        }
    }

    fn after(&self, action: Option<ChartAction>) -> String {
        chart_editing::edit_text(&self.text, &action.expect("an edit")).expect("the edit is taken")
    }

    fn said(&self) -> String {
        ChartTool::status(&self.context.borrow())
    }
}

#[test]
fn a_mark_pressed_is_selected_alone_and_delete_takes_only_it_off() {
    for (kind, bar, gone, said) in [
        ("dynamic", 1, "dyn mf\n", "mf on beat 1 of bar 1"),
        ("hairpin", 1, "hairpin < 1..+1:2\n", "Crescendo from bar 1"),
        ("cue", 5, "@drums \"Fill\"\n", "drums: “Fill” at bar 5"),
        ("tempo", 5, "->96 ", "Tempo 96 at bar 5"),
        ("mark", 6, ">", "Accent on beat 1 of bar 6"),
        ("time", 7, "T3/4 ", "3/4 at bar 7"),
        ("key", 8, "bEb ", "Key of Eb from bar 8"),
    ] {
        let mut song = Try::new(SONG);
        song.press(kind, bar, 1);
        assert_eq!(song.said(), format!("Normal mode · {said}"), "{kind}");
        assert_eq!(
            song.context.borrow().marked_at(&song.geometry).len(),
            1,
            "{kind}: it alone is drawn selected"
        );
        let action = song.key("Delete", false);
        assert_eq!(song.after(action), SONG.replacen(gone, "", 1), "{kind}");
        assert_eq!(song.context.borrow().marked(), None);
    }
}

#[test]
fn words_over_and_under_a_bar_go_one_at_a_time() {
    for (words, gone) in [("Tracks only", "\"Tracks only\" "), ("Lift", "^\"Lift\" ")] {
        let mut song = Try::new(SONG);
        let at = song
            .geometry
            .of_kind("text")
            .find(|a| a.text("mark_words") == words)
            .expect("drawn")
            .rect;
        let at = Point {
            x: at.x + at.w / 2.0,
            y: at.y + at.h / 2.0,
        };
        song.tool.input(
            &song.geometry,
            &Input::Press {
                at,
                mark: None,
                anchors: Vec::new(),
                held: tool::Held::default(),
                button: Button::Left,
                clicks: 1,
            },
        );
        let action = song.key("Delete", false);
        assert_eq!(song.after(action), SONG.replacen(gone, "", 1));
    }
}

#[test]
fn a_mark_pressed_twice_is_typed_again() {
    for (kind, bar, typed, from, to) in [
        ("dynamic", 1, "ff", "dyn mf", "dyn ff"),
        ("tempo", 5, "104", "->96", "->104"),
        ("time", 7, "6/8", "T3/4", "T6/8"),
        ("cue", 5, "@drums Build", "\"Fill\"", "\"Build\""),
        ("key", 8, "Bb", "bEb", "bBb"),
    ] {
        let mut song = Try::new(SONG);
        song.press(kind, bar, 1).press(kind, bar, 2);
        for c in typed.chars() {
            assert_eq!(song.key(&c.to_string(), false), None);
        }
        let action = song.key("Enter", false);
        assert_eq!(song.after(action), SONG.replacen(from, to, 1), "{kind}");
    }
    // What can't be read stays open, and says why.
    let mut song = Try::new(SONG);
    song.press("tempo", 5, 1).key("Enter", false);
    song.key("x", false);
    assert_eq!(song.key("Enter", false), None);
    assert_eq!(song.said(), "A tempo is a number from 20 to 400");
    // Entered as it was: no edit.
    let mut song = Try::new(SONG);
    song.press("dynamic", 1, 2);
    assert_eq!(song.key("Enter", false), None);
}

#[test]
fn a_hairpin_is_made_longer_and_shorter_by_a_beat() {
    let mut song = Try::new(SONG);
    song.press("hairpin", 1, 1);
    let longer = song.key("ArrowRight", true);
    assert_eq!(song.after(longer), SONG.replacen("+1:2", "+1:3", 1));
    // Back twice, across the barline's first beat, into bar 1.
    song.key("ArrowLeft", true);
    song.key("ArrowLeft", true);
    let shorter = song.key("ArrowLeft", true);
    assert_eq!(song.after(shorter), SONG.replacen("+1:2", "+0", 1));
}

#[test]
fn an_action_that_is_not_the_marks_lets_it_go() {
    let mut song = Try::new(SONG);
    song.press("dynamic", 1, 1);
    song.key("ArrowRight", false);
    assert_eq!(song.context.borrow().marked(), None);
}
