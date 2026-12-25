use std::cell::RefCell;
use std::rc::Rc;

use keyflow_lang::edit::{Pos, TICKS_PER_WHOLE};
use tool::{Button, Input, Out, Tool, Value as Field};

use super::*;
use crate::tools::{self, ChartTool, Shared};

mod walk;

/// A staff step in the pages below, pixels: a notehead is two.
const STEP: f64 = 5.0;

/// A chart of 4/4 bars in C whose melodies are `bars`.
fn chart(bars: &[&str]) -> String {
    let bars: Vec<String> = bars.iter().map(|bar| format!("<< C ; m{{ {bar} }} >>")).collect();
    format!("Song\n120bpm 4/4 #C\n\nvs {}\n| {} |\n", bars.len(), bars.join(" | "))
}

/// `ticks` as the tests write them: 96 a quarter.
fn shown(ticks: u32) -> u32 {
    ticks * 384 / TICKS_PER_WHOLE
}

/// The page of `model` as the engraving publishes it: bars 400 wide side by
/// side, a pixel a tick, each head on its step (middle C's bottom at 200).
fn geometry(model: &Model) -> Geometry {
    let mut anchors = Vec::new();
    for (n, bar) in model.score.bars.iter().enumerate() {
        let left = n as f64 * 400.0;
        let number = Field::Num(n as f64 + 1.0);
        anchors.push(
            Anchor::new(
                format!("bar:{}", n + 1).as_str(),
                "bar",
                Rect {
                    x: left,
                    y: 100.0,
                    w: 400.0,
                    h: 40.0,
                },
            )
            .with("number", number.clone()),
        );
        for (tick, event) in bar.starts().into_iter().map(shown).zip(&bar.events) {
            let at = |kind: &str, id: String, y: f64| {
                Anchor::new(
                    id.as_str(),
                    kind,
                    Rect {
                        x: left + f64::from(tick),
                        y,
                        w: 12.0,
                        h: 2.0 * STEP,
                    },
                )
                .with("bar", number.clone())
                .with("tick", Field::Num(f64::from(tick) * 5.0))
                .with("voice", Field::Num(0.0))
            };
            if event.pitch().is_none() {
                // A slash is drawn as a head, on the middle line.
                let slash = event.kind == EventKind::Slash;
                let kind = if slash { "note" } else { "rest" };
                let nth = if slash { ".0" } else { "" };
                anchors.push(at(kind, format!("{kind}:{}.0.{tick}{nth}", n + 1), 115.0).with("nth", Field::Num(0.0)));
            }
            for (nth, note) in event.notes().into_iter().enumerate() {
                let y = 200.0 - f64::from(note.step() - 28) * STEP;
                anchors.push(at("note", format!("note:{}.0.{tick}.{nth}", n + 1), y).with("nth", Field::Num(nth as f64)));
            }
        }
    }
    Geometry {
        view: "keyflow".into(),
        anchors,
        ..Geometry::default()
    }
}

/// The chart tool over a chart, pressed and typed at as the page does it.
struct Page {
    tool: ChartTool,
    context: Shared,
}

impl Page {
    fn new(bars: &[&str]) -> Page {
        let context: Shared = Rc::new(RefCell::new(Context::default()));
        let page = Page {
            tool: ChartTool::new(context.clone()),
            context,
        };
        page.read(&chart(bars));
        page
    }

    fn read(&self, text: &str) {
        self.context.borrow_mut().model = Some(Rc::new(Model::read(text).expect("the chart reads")));
    }

    fn model(&self) -> Rc<Model> {
        self.context.borrow().model.clone().expect("a model")
    }

    /// The edit `out` makes, written into the chart and read again.
    fn wrote(&self, out: Out<ChartAction>) -> usize {
        let Out::Commit(actions) = out else { return 0 };
        for action in &actions {
            let ChartAction::SetChartText { text } = action else {
                panic!("an edit of the text: {action:?}")
            };
            self.read(text);
        }
        actions.len()
    }

    fn send(&mut self, input: &Input) -> usize {
        let geometry = geometry(&self.model());
        let out = self.tool.input(&geometry, input);
        self.wrote(out)
    }

    fn down(&mut self, at: Point, held: tool::Held) -> usize {
        let anchors = geometry(&self.model()).at(at).into_iter().map(|a| a.id.to_string()).collect();
        self.send(&Input::Press {
            at,
            mark: None,
            anchors,
            held,
            button: Button::Left,
            clicks: 1,
        })
    }

    fn up(&mut self, at: Point) -> usize {
        self.send(&Input::Release {
            at,
            held: tool::Held::default(),
        })
    }

    fn click(&mut self, id: &str, held: tool::Held) {
        let at = self.on(id);
        assert_eq!(self.down(at, held) + self.up(at), 0, "a click writes nothing");
    }

    fn drag(&mut self, from: Point, to: Point) -> usize {
        self.down(from, tool::Held::default());
        self.send(&Input::Move {
            at: Point {
                x: (from.x + to.x) / 2.0,
                y: (from.y + to.y) / 2.0,
            },
            held: tool::Held::default(),
        });
        self.send(&Input::Move {
            at: to,
            held: tool::Held::default(),
        });
        self.up(to)
    }

    /// The middle of the anchor `id`.
    fn on(&self, id: &str) -> Point {
        let rect = geometry(&self.model()).get(id).unwrap_or_else(|| panic!("no {id}")).rect;
        Point {
            x: rect.x + rect.w / 2.0,
            y: rect.y + rect.h / 2.0,
        }
    }

    /// The edits `action` makes.
    fn run(&mut self, action: ChartViewAction) -> usize {
        let edit = tools::run(&mut self.context.borrow_mut(), action);
        self.wrote(edit.map_or(Out::Nothing, |action| Out::Commit(vec![action])))
    }

    /// What's selected, as `bar.tick` with the note of a chord.
    fn picked(&self) -> Vec<String> {
        let context = self.context.borrow();
        context
            .input
            .state
            .picks
            .iter()
            .map(|p| {
                format!(
                    "{}.{}{}",
                    p.bar + 1,
                    shown(p.tick),
                    p.head.map_or(String::new(), |h| format!("/{h}"))
                )
            })
            .collect()
    }

    /// Bar `n`'s notes (from 1): each its pitches and length.
    fn bar(&self, n: usize) -> String {
        let model = self.model();
        let events = model.score.bars[n - 1].events.iter().map(|event| {
            let notes: Vec<String> = event.notes().iter().map(|p| p.name()).collect();
            format!(
                "{}:{}",
                if notes.is_empty() { "r".to_owned() } else { notes.join("+") },
                shown(event.duration.ticks())
            )
        });
        events.collect::<Vec<_>>().join(" ")
    }

    fn said(&self) -> String {
        ChartTool::status(&self.context.borrow())
    }
}

const PLAIN: tool::Held = tool::Held {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};
const SHIFT: tool::Held = tool::Held { shift: true, ..PLAIN };
const META: tool::Held = tool::Held { meta: true, ..PLAIN };

#[test]
fn a_press_picks_one_note_and_one_head_of_a_chord_and_a_rest() {
    let mut page = Page::new(&["C:44 <E:4 G:4>4 r4 F:44"]);
    page.click("note:1.0.0.0", PLAIN);
    assert_eq!(page.picked(), ["1.0"]);
    assert!(page.said().contains("Note C"), "{}", page.said());
    page.click("note:1.0.96.1", PLAIN);
    assert_eq!(page.picked(), ["1.96/1"]);
    page.click("rest:1.0.192", PLAIN);
    assert_eq!(page.picked(), ["1.192"]);
    // Close by is on it; the paper isn't.
    let near = page.on("note:1.0.288.0");
    page.down(
        Point {
            x: near.x + 9.0,
            y: near.y,
        },
        PLAIN,
    );
    page.up(near);
    assert_eq!(page.picked(), ["1.288"]);
    page.down(Point { x: 5000.0, y: 5000.0 }, PLAIN);
    assert!(page.picked().is_empty());
}

#[test]
fn shift_takes_all_between_and_ctrl_adds_and_takes_away() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44", "G:44 A:44 B:44 C:44"]);
    page.click("note:1.0.192.0", PLAIN);
    page.click("note:2.0.96.0", SHIFT);
    assert_eq!(page.picked(), ["1.192", "1.288", "2.0", "2.96"]);
    // From what was pressed first, the other way.
    page.click("note:1.0.0.0", SHIFT);
    assert_eq!(page.picked(), ["1.0", "1.96", "1.192"]);
    page.click("note:1.0.96.0", META);
    page.click("note:2.0.0.0", META);
    assert_eq!(page.picked(), ["1.0", "1.192", "2.0"]);
}

#[test]
fn escape_clears_and_a_bar_is_its_notes() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44", "G:44 A:44 B:44 C:44"]);
    page.down(Point { x: 550.0, y: 101.0 }, PLAIN);
    page.up(Point { x: 550.0, y: 101.0 });
    assert_eq!(page.context.borrow().editing.selected, Selected::Bar(2));
    assert_eq!(page.picked().len(), 4);
    page.run(ChartViewAction::LeaveChartInput);
    assert!(page.picked().is_empty());
    assert_eq!(page.context.borrow().editing.selected, Selected::Nothing);
}

#[test]
fn a_note_dragged_moves_by_steps_and_is_one_edit() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44"]);
    let was = page.bar(1);
    let from = page.on("note:1.0.96.0");
    // A hand that shakes moves nothing.
    assert_eq!(
        page.drag(
            from,
            Point {
                x: from.x + 1.0,
                y: from.y - 2.0
            }
        ),
        0
    );
    assert_eq!(page.bar(1), was);
    assert_eq!(
        page.drag(
            from,
            Point {
                x: from.x,
                y: from.y - 3.0 * STEP
            }
        ),
        1,
        "one edit: {}",
        page.said()
    );
    let names: Vec<String> = page.bar(1).split(' ').map(|e| e.chars().next().unwrap().to_string()).collect();
    assert_eq!(names, ["C", "G", "E", "F"]);
    assert_eq!(page.picked(), ["1.96"], "still the one selected");
}

#[test]
fn several_selected_are_dragged_together_and_a_click_leaves_one() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44"]);
    page.click("note:1.0.0.0", PLAIN);
    page.click("note:1.0.96.0", SHIFT);
    let from = page.on("note:1.0.96.0");
    assert_eq!(
        page.drag(
            from,
            Point {
                x: from.x,
                y: from.y - STEP
            }
        ),
        1
    );
    assert_eq!(page.picked().len(), 2);
    let names: Vec<String> = page.bar(1).split(' ').map(|e| e.chars().next().unwrap().to_string()).collect();
    assert_eq!(names, ["D", "E", "E", "F"]);
    page.click("note:1.0.0.0", PLAIN);
    assert_eq!(page.picked(), ["1.0"]);
}

#[test]
fn escape_in_a_drag_puts_it_all_back() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44"]);
    page.click("note:1.0.0.0", PLAIN);
    let from = page.on("note:1.0.96.0");
    page.down(from, PLAIN);
    page.send(&Input::Move {
        at: Point {
            x: from.x,
            y: from.y - 20.0,
        },
        held: PLAIN,
    });
    assert!(matches!(page.context.borrow().dragging, Some(Drag::Notes { by: 4, .. })));
    let was = page.bar(1);
    page.send(&Input::Cancel);
    assert_eq!((page.up(from), page.bar(1)), (0, was));
    assert_eq!(page.picked(), ["1.0"]);
}

#[test]
fn notes_carried_sideways_by_touch_go_to_another_place() {
    use crate::touch::{Held, Made};
    let mut page = Page::new(&["C:44 D:44 E:44 F:44", "r1"]);
    page.click("note:1.0.0.0", PLAIN);
    page.click("note:1.0.96.0", SHIFT);
    let (from, to) = (page.on("note:1.0.96.0"), page.on("rest:2.0.0"));
    let geometry = geometry(&page.model());
    let made = {
        let mut context = page.context.borrow_mut();
        let mut held = Held::begin(&mut context, &geometry, from, 20.0).expect("holds the note");
        let by = |x, y| Point { x, y };
        held.moved(&mut context, &geometry, by(to.x - from.x, 5.0), 1.0);
        assert!(held.goes_to(&geometry).is_some());
        let drawn = held.shadow(&context, &geometry, by(0.0, 0.0), 1.0).expect("drawn");
        assert_eq!((drawn.at.bar, drawn.top), (1, 100.0), "drawn where it goes");
        held.lifted(&mut context, None)
    };
    let Made::Edit(chart::ChartAction::SetChartText { text }) = made else {
        panic!("one edit, not {made:?}")
    };
    page.read(&text);
    assert_eq!(
        (page.bar(1).as_str(), page.bar(2).as_str()),
        ("r:192 E4:96 C4:96", "D4:96 r:96 r:192")
    );
}

#[test]
fn notes_dragged_sideways_go_to_another_place_or_are_copied_there() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44", "r1", "r1"]);
    page.click("note:1.0.0.0", PLAIN);
    page.click("note:1.0.96.0", SHIFT);
    // The second of them dragged to bar 2: the first goes before it.
    let there = |page: &Page, id: &str| page.on(id);
    let (from, to) = (there(&page, "note:1.0.96.0"), there(&page, "rest:2.0.0"));
    page.down(from, PLAIN);
    page.send(&Input::Move {
        at: Point { x: to.x, y: from.y },
        held: PLAIN,
    });
    assert!(
        matches!(page.context.borrow().dragging, Some(Drag::Carry { copy: false, .. })),
        "{:?}",
        page.context.borrow().dragging
    );
    assert_eq!(page.up(Point { x: to.x, y: from.y }), 1, "one edit");
    assert_eq!(
        (page.bar(1).as_str(), page.bar(2).as_str()),
        ("r:192 E4:96 C4:96", "D4:96 r:96 r:192"),
        "over what was there"
    );
    assert_eq!(page.picked(), ["1.288", "2.0"]);
    // With Ctrl held, a copy.
    let (from, to) = (there(&page, "note:2.0.0.0"), there(&page, "rest:3.0.0"));
    page.click("note:2.0.0.0", PLAIN);
    page.down(from, PLAIN);
    let held = tool::Held { ctrl: true, ..PLAIN };
    page.send(&Input::Move {
        at: Point { x: to.x, y: from.y },
        held,
    });
    assert_eq!(page.up(Point { x: to.x, y: from.y }), 1);
    assert_eq!(
        (page.bar(2).as_str(), page.bar(3).as_str()),
        ("D4:96 r:96 r:192", "D4:96 r:96 r:192")
    );
}

#[test]
fn a_box_takes_what_it_goes_round() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44", "G:44 A:44 B:44 C:44"]);
    page.drag(Point { x: 80.0, y: 20.0 }, Point { x: 420.0, y: 260.0 });
    assert_eq!(page.picked(), ["1.96", "1.192", "1.288", "2.0"]);
    assert!(page.context.borrow().dragging.is_none());
    // Shift adds what's in another.
    page.down(Point { x: 480.0, y: 20.0 }, SHIFT);
    page.send(&Input::Move {
        at: Point { x: 520.0, y: 260.0 },
        held: SHIFT,
    });
    page.up(Point { x: 520.0, y: 260.0 });
    assert_eq!(page.picked(), ["1.96", "1.192", "1.288", "2.0", "2.96"]);
}

#[test]
fn the_arrows_go_note_by_note_and_change_the_one_selected() {
    use ChartViewAction as A;
    let mut page = Page::new(&["C:44 <E:4 G:4>4 r4 F:44", "G:44 A:44 B:44 C:44"]);
    page.click("note:1.0.0.0", PLAIN);
    page.run(A::StepChart { by: 1 });
    assert_eq!(page.picked(), ["1.96/1"], "a chord's top note");
    page.run(A::StepQuality { up: false });
    assert_eq!(page.picked(), ["1.96/0"]);
    page.run(A::StepChart { by: 1 });
    assert_eq!(page.picked(), ["1.192"]);
    page.run(A::StepChartBar { by: 1 });
    assert_eq!(page.picked(), ["2.0"]);
    page.run(A::ExtendChartSelection { by: 1 });
    page.run(A::ExtendChartSelection { by: 1 });
    page.run(A::ExtendChartSelection { by: -1 });
    assert_eq!(page.picked(), ["2.0", "2.96"]);
    page.run(A::ChartToFirst);
    assert_eq!(page.picked(), ["1.0"]);
    page.run(A::ChartToLast);
    assert_eq!(page.picked(), ["2.288"]);
    assert_eq!(page.run(A::StepDiatonic { up: true }), 1);
    assert!(page.bar(2).contains(" D"), "{}", page.bar(2));
}

#[test]
fn a_selection_reaches_by_the_bar_and_to_the_ends_of_the_chart() {
    use ChartViewAction as A;
    let mut page = Page::new(&["C:44 D:44 E:44 F:44", "G:42 A:42", "B:41"]);
    page.click("note:1.0.96.0", PLAIN);
    page.run(A::ExtendChartSelectionBar { by: 1 });
    assert_eq!(page.picked(), ["1.96", "1.192", "1.288"], "to the end of its bar");
    page.run(A::ExtendChartSelectionBar { by: 1 });
    assert_eq!(page.picked(), ["1.96", "1.192", "1.288", "2.0", "2.192"]);
    page.run(A::ExtendChartToFirst);
    assert_eq!(page.picked(), ["1.0", "1.96"], "from where it began, the other way");
    page.run(A::ExtendChartToLast);
    assert_eq!(page.picked(), ["1.96", "1.192", "1.288", "2.0", "2.192", "3.0"]);
}

#[test]
fn bars_selected_reach_either_way_from_where_they_began() {
    use ChartViewAction as A;
    let bar = "C:44 D:44 E:44 F:44";
    let mut page = Page::new(&[bar; 5]);
    let selected = |page: &Page| page.context.borrow().editing.selected;
    let bars = |from, to| Selected::Bars { from, to };
    {
        let mut context = page.context.borrow_mut();
        let bars = (1..=5)
            .map(|number| chart::PageBar {
                number,
                ..chart::PageBar::default()
            })
            .collect();
        context.page.sections = vec![chart::PageSection {
            name: "Verse".into(),
            bars,
        }];
        context.editing.selected = Selected::Bar(3);
    }
    page.run(A::ExtendChartSelection { by: -1 });
    page.run(A::ExtendChartSelection { by: -1 });
    assert_eq!(selected(&page), bars(1, 3), "further back, not in again");
    for _ in 0..3 {
        page.run(A::ExtendChartSelectionBar { by: 1 });
    }
    assert_eq!(selected(&page), bars(3, 4), "back past where it began, and on");
    page.run(A::ExtendChartToFirst);
    assert_eq!(selected(&page), bars(1, 3));
    // All of it, from note input too: its notes there to be changed at once.
    page.run(A::NoteInputByName);
    page.run(A::SelectWholeChart);
    assert_eq!((selected(&page), page.picked().len()), (bars(1, 5), 20));
    assert_eq!(page.run(A::StepOctave { up: true }), 1);
    assert_eq!(page.bar(5).matches('5').count(), 4, "{}", page.bar(5));
}

#[test]
fn a_chord_s_length_changes_with_all_its_notes() {
    let mut page = Page::new(&["<C:4 E:4 G:4>4 r4 r2"]);
    page.click("note:1.0.0.1", PLAIN);
    assert_eq!(page.run(ChartViewAction::ChartDigit { digit: 6 }), 1);
    let first = page.bar(1);
    let first = first.split(' ').next().unwrap();
    assert!(first.ends_with(":192") && first.matches('+').count() == 2, "{first}");
}

#[test]
fn sharps_go_to_double_sharps_and_back_to_the_key_s() {
    use ChartViewAction as A;
    let mut page = Page::new(&["F:44 r4 r2"]);
    page.click("note:1.0.0.0", PLAIN);
    let alter = |page: &Page| page.model().score.bars[0].events[0].notes()[0].alter;
    let mut seen = Vec::new();
    for _ in 0..3 {
        page.run(A::SetAccidental { by: 1 });
        seen.push(alter(&page));
    }
    assert_eq!(seen, [1, 2, 0]);
    page.run(A::SetAccidental { by: -1 });
    page.run(A::SetAccidental { by: 0 });
    assert_eq!(alter(&page), 0);
}

#[test]
fn delete_makes_a_rest_and_takes_one_note_from_a_chord() {
    let mut page = Page::new(&["<C:4 E:4>4 D:44 r2"]);
    page.click("note:1.0.0.1", PLAIN);
    page.run(ChartViewAction::ChartDelete);
    assert_eq!(page.model().score.bars[0].events[0].notes().len(), 1);
    page.click("note:1.0.96.0", PLAIN);
    page.run(ChartViewAction::ChartDelete);
    assert!(page.model().score.bars[0].events[1].pitch().is_none());
    assert_eq!(page.model().score.bars.len(), 1);
}

#[test]
fn a_letter_begins_note_input_there_and_escape_leaves_its_note_selected() {
    use ChartViewAction as A;
    let mut page = Page::new(&["C:44 D:44 E:44 F:44"]);
    page.click("note:1.0.96.0", PLAIN);
    assert_eq!(page.run(A::ChartLetter { letter: 'A' }), 1);
    assert!(page.context.borrow().input.mode().is_input());
    assert!(page.bar(1).split(' ').nth(1).unwrap().starts_with('A'), "{}", page.bar(1));
    page.run(A::LeaveChartInput);
    assert_eq!(page.picked(), ["1.96"]);
    assert_eq!(
        page.context.borrow().input.state.selected,
        Some(Pos {
            bar: 0,
            tick: TICKS_PER_WHOLE / 4
        })
    );
}

#[test]
fn notes_are_copied_repeated_pasted_and_cut() {
    let mut page = Page::new(&["C:44 D:44 r2", "r1"]);
    page.click("note:1.0.0.0", PLAIN);
    page.click("note:1.0.96.0", SHIFT);
    assert_eq!(page.run(ChartViewAction::ChartCopy), 0);
    assert!(
        page.context
            .borrow()
            .said
            .as_deref()
            .is_some_and(|said| said.contains("2 notes copied"))
    );
    assert_eq!(page.run(ChartViewAction::RepeatNote), 1, "after themselves, one edit");
    assert_eq!(page.picked(), ["1.192", "1.288"]);
    let names = |page: &Page, bar: usize| page.bar(bar).split(' ').map(|e| e.chars().next().unwrap()).collect::<String>();
    assert_eq!(names(&page, 1), "CDCD");
    page.click("rest:2.0.0", PLAIN);
    assert_eq!(page.run(ChartViewAction::ChartPaste), 1);
    assert_eq!(
        (names(&page, 2).as_str(), page.picked()),
        ("CDr", vec!["2.0".to_owned(), "2.96".to_owned()])
    );
    // Past the end, a bar is added for them.
    page.click("note:2.0.96.0", PLAIN);
    page.click("rest:2.0.192", SHIFT);
    assert_eq!(page.run(ChartViewAction::RepeatNote), 1);
    assert_eq!(names(&page, 3), "Drrr", "what was pasted ends where a rest does");
    assert_eq!(page.picked(), ["3.0", "3.96", "3.192"], "its rests too");
    assert_eq!(page.run(ChartViewAction::ChartCut), 1);
    assert_eq!(page.bar(3), "r:384");
}

#[test]
fn what_was_copied_is_pasted_at_half_or_double_its_length_or_swapped() {
    use ChartViewAction as A;
    let mut page = Page::new(&["C:44 D:44. E:48 F:44", "r1", "r1", "G:42 A:42"]);
    page.click("note:1.0.0.0", PLAIN);
    page.click("note:1.0.288.0", SHIFT);
    page.run(A::ChartCopy);
    page.click("rest:2.0.0", PLAIN);
    assert_eq!(page.run(A::ChartPasteHalf), 1);
    assert_eq!(page.bar(2), "C4:48 D4:72 E4:24 F4:48 r:192");
    page.click("rest:3.0.0", PLAIN);
    page.click("note:2.0.0.0", PLAIN);
    assert_eq!(page.run(A::ChartPasteDouble), 1);
    assert_eq!(
        (page.bar(2).as_str(), page.bar(3).as_str()),
        ("C4:192 D4:192", "D4:96 E4:96 F4:192"),
        "a note past the barline tied over it"
    );
    // The two of bar 4 for the first of them, which is then what is copied.
    page.click("note:1.0.0.0", PLAIN);
    page.run(A::ChartCopy);
    page.click("note:4.0.0.0", PLAIN);
    assert_eq!(page.run(A::ChartSwap), 1);
    assert_eq!(page.bar(4), "C4:96 r:96 A4:192");
    page.click("note:4.0.192.0", PLAIN);
    page.run(A::ChartPaste);
    assert_eq!(page.bar(4), "C4:96 r:96 G4:192", "what was there before is what's copied now");
}

#[test]
fn a_slur_and_an_accent_go_on_the_notes_selected() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44"]);
    page.click("note:1.0.0.0", PLAIN);
    page.click("note:1.0.192.0", SHIFT);
    assert_eq!(page.run(ChartViewAction::ToggleSlur), 1);
    assert_eq!(
        page.run(ChartViewAction::ToggleChordMark {
            articulation: Articulation::Accent
        }),
        1
    );
    let line = page.model().score.bars[0].to_melody();
    assert_eq!(line.matches("->").count(), 3, "{line}");
    assert!(line.contains('(') && line.contains(')'), "{line}");
}

#[test]
fn a_drum_note_s_marks_go_on_the_notes_selected_and_off() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44"]);
    let line = |page: &Page| page.model().score.bars[0].to_melody();
    page.click("note:1.0.0.0", PLAIN);
    page.click("note:1.0.96.0", SHIFT);
    for mark in [NoteMark::Cross, NoteMark::Ghost, NoteMark::Tremolo] {
        assert_eq!(page.run(ChartViewAction::ToggleNoteMark { mark }), 1);
    }
    assert_eq!(line(&page), "m{ C:44-x-ghost-trem1 D:44-x-ghost-trem1 E:44 F:44 }");
    page.run(ChartViewAction::ToggleNoteMark { mark: NoteMark::Ghost });
    page.run(ChartViewAction::ToggleNoteMark { mark: NoteMark::Tremolo });
    assert_eq!(line(&page), "m{ C:44-x-trem2 D:44-x-trem2 E:44 F:44 }");
}

#[test]
fn flams_drags_and_grace_notes_take_each_other_s_place_on_the_notes_selected() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44"]);
    page.click("note:1.0.0.0", PLAIN);
    page.click("note:1.0.96.0", SHIFT);
    let flam = ChartViewAction::ToggleNoteMark { mark: NoteMark::Flam };
    let drag = ChartViewAction::ToggleNoteMark { mark: NoteMark::Drag };
    for (action, written) in [
        (flam, "C:44-flam D:44-flam"),
        (drag, "C:44-drag D:44-drag"),
        (ChartViewAction::AddGraceNote, "C:44-grace:B3 D:44-grace:C4"),
        (ChartViewAction::AddGraceNote, "C:44 D:44"),
    ] {
        assert_eq!(page.run(action), 1);
        assert_eq!(page.model().score.bars[0].to_melody(), format!("m{{ {written} E:44 F:44 }}"));
    }
}

#[test]
fn x_flips_the_stems_of_the_notes_selected_and_back() {
    let mut page = Page::new(&["C:44 D:44-x E:44 F:44"]);
    page.click("note:1.0.0.0", PLAIN);
    page.click("note:1.0.96.0", SHIFT);
    for written in ["C:44-down D:44-x-down", "C:44 D:44-x"] {
        assert_eq!(page.run(ChartViewAction::FlipStem), 1);
        assert_eq!(page.model().score.bars[0].to_melody(), format!("m{{ {written} E:44 F:44 }}"));
    }
}

#[test]
fn a_fall_a_staccatissimo_and_let_ring_go_on_a_note_and_off() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44"]);
    page.click("note:1.0.96.0", PLAIN);
    for (mark, written) in [
        (NoteMark::Fall, "D:44-fall"),
        (NoteMark::Staccatissimo, "D:44-!"),
        (NoteMark::LetRing, "D:44-lv"),
    ] {
        for on in [true, false] {
            assert_eq!(page.run(ChartViewAction::ToggleNoteMark { mark }), 1);
            let line = page.model().score.bars[0].to_melody();
            assert_eq!(line.contains(written), on, "{line}");
        }
    }
}

#[test]
fn ctrl_delete_on_part_of_a_bar_closes_up_and_on_a_whole_one_removes_it() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44", "G:41"]);
    page.click("note:1.0.96.0", PLAIN);
    assert_eq!(page.run(ChartViewAction::ChartRemoveBar), 1);
    assert_eq!(page.bar(1), "C4:96 E4:96 F4:96 G4:96");
    assert_eq!(page.picked(), ["1.96"], "the note now there");
    page.click("note:1.0.0.0", PLAIN);
    page.click("note:1.0.288.0", SHIFT);
    let out = tools::run(&mut page.context.borrow_mut(), ChartViewAction::ChartRemoveBar);
    assert_eq!(out, Some(ChartAction::RemoveBar { bar: 1 }));
}

#[test]
fn ctrl_delete_on_notes_that_fill_several_bars_removes_them_all() {
    let bars = ["C:44 D:44 E:44 F:44", "G:41", "A:42 B:42", "C:41"];
    let lines: Vec<String> = bars.iter().map(|bar| format!("<< C ; m{{ {bar} }} >>\n")).collect();
    let text = format!("Song\n120bpm 4/4 #C\n\nvs 4\n{}", lines.concat());
    let mut page = Page::new(&["C:41"]);
    page.read(&text);
    page.click("note:2.0.0.0", PLAIN);
    page.click("note:3.0.192.0", SHIFT);
    {
        let mut context = page.context.borrow_mut();
        assert_eq!(
            tools::run(&mut context, ChartViewAction::ChartRemoveBar),
            Some(ChartAction::RemoveBars { from: 2, to: 3 })
        );
        assert_eq!(context.editing.selected, Selected::Bar(2));
        // Every bar of the chart can't go: none does.
        context.editing.selected = Selected::Bars { from: 1, to: 4 };
        assert_eq!(tools::run(&mut context, ChartViewAction::ChartRemoveBar), None);
        assert!(context.more.is_empty() && context.said.is_some());
    }
}

#[test]
fn notes_made_slashes_stay_selected_and_a_press_picks_one() {
    let mut page = Page::new(&["C:44 D:44 E:42"]);
    page.click("note:1.0.0.0", PLAIN);
    page.click("note:1.0.96.0", SHIFT);
    assert_eq!(page.run(ChartViewAction::ToggleSpelling), 1);
    assert_eq!(page.model().score.bars[0].to_melody(), "m{ /4 /4 E:42 }");
    let model = page.model();
    let geometry = geometry(&model);
    let picks = page.context.borrow().input.state.picks.clone();
    let marked: Vec<&str> = drawn(&geometry, &model.score, &picks)
        .iter()
        .map(|anchor| anchor.id.as_str())
        .collect();
    assert_eq!(marked, ["note:1.0.0.0", "note:1.0.96.0"]);
    page.click("note:1.0.96.0", PLAIN);
    assert_eq!(page.picked(), ["1.96"]);
}

#[test]
fn a_note_is_divided_in_place_and_its_notes_picked_one_by_one() {
    let mut page = Page::new(&["C:44 D:44 r2"]);
    page.click("note:1.0.0.0", PLAIN);
    assert_eq!(page.run(ChartViewAction::MakeTuplet { notes: 5 }), 1);
    let line = |page: &Page| page.model().score.bars[0].to_melody();
    assert_eq!(line(&page), "m{ C:416t5 r16t5 r16t5 r16t5 r16t5 D:44 r2 }");
    assert_eq!(page.picked(), ["1.0"], "the first of them");
    for _ in 0..4 {
        page.run(ChartViewAction::ExtendChartSelection { by: 1 });
    }
    assert_eq!(page.run(ChartViewAction::ChartDelete), 1);
    assert_eq!(line(&page), "m{ r4 D:44 r2 }", "all of it deleted: plain rest");
}

#[test]
fn a_note_lengthened_past_the_last_bar_gets_a_bar_to_go_on_in() {
    let mut page = Page::new(&["r2. C:44"]);
    page.click("note:1.0.288.0", PLAIN);
    assert_eq!(page.run(ChartViewAction::ChartDigit { digit: 6 }), 1);
    assert_eq!((page.model().score.bars.len(), page.bar(2)), (2, "C4:96 r:96 r:192".to_owned()));
}

/// A bar of chords is drawn as slashes, and with its own rests: each is its
/// beat's, for the chord there, never the empty line's rest under them all.
#[test]
fn a_slash_or_a_rest_of_a_bar_of_chords_is_no_note() {
    let anchor = |kind: &str, bar: f64, beat: f64| {
        let rect = Rect {
            x: beat * 100.0,
            y: 115.0,
            w: 12.0,
            h: 10.0,
        };
        let anchor = Anchor::new(format!("{kind}:{bar}.0.{beat}").as_str(), kind, rect)
            .with("bar", Field::Num(bar))
            .with("tick", Field::Num(beat * 480.0))
            .with("voice", Field::Num(0.0));
        if kind == "note" {
            anchor.with("nth", Field::Num(0.0))
        } else {
            anchor
        }
    };
    let on = |text: &str, anchor: Anchor| {
        let model = Model::read(text).expect("reads");
        let middle = Point {
            x: anchor.rect.x + 6.0,
            y: anchor.rect.y + 5.0,
        };
        let geometry = Geometry {
            view: "keyflow".into(),
            anchors: vec![anchor],
            ..Geometry::default()
        };
        at(&geometry, &model.score, middle).map(|(pick, _)| pick.pos())
    };
    let chords = "Song\n4/4 #C\n\nvs 2\nBb\nG_2 r2\n";
    for beat in 0..4 {
        assert_eq!(on(chords, anchor("note", 1.0, f64::from(beat))), None, "beat {beat}");
    }
    assert_eq!(on(chords, anchor("rest", 2.0, 2.0)), None);
    // An empty bar's rest is one to change.
    assert_eq!(
        on("Song\n4/4 #C\n\nvs 1\nr1\n", anchor("rest", 1.0, 0.0)),
        Some(Pos { bar: 0, tick: 0 })
    );
}

#[test]
fn delete_empties_a_bar_s_melody_and_never_removes_the_bar() {
    use ChartViewAction as A;
    let mut page = Page::new(&["C:44 D:44 E:44 F:44", "G:41"]);
    page.down(Point { x: 550.0, y: 101.0 }, PLAIN);
    page.up(Point { x: 550.0, y: 101.0 });
    assert_eq!(page.run(A::ChartDelete), 1);
    assert_eq!(page.bar(2), "r:384");
    assert_eq!(page.run(A::ChartDelete), 0);
    assert_eq!(page.context.borrow().said.as_deref(), Some("Ctrl+Delete removes the bar"));
}

#[test]
fn a_sharp_of_the_key_doesn_t_go_on_to_a_double_sharp() {
    let mut page = Page::new(&["C:41"]);
    page.read(&chart(&["F#:44 C:44 r2"]).replace("#C", "#G"));
    let names = |page: &Page| page.bar(1).replace(":96", "");
    page.click("note:1.0.0.0", PLAIN);
    page.run(ChartViewAction::SetAccidental { by: 1 });
    assert_eq!(names(&page), "F♯4 C4 r:192", "the key's own");
    page.click("note:1.0.96.0", PLAIN);
    page.run(ChartViewAction::SetAccidental { by: 1 });
    page.run(ChartViewAction::SetAccidental { by: 1 });
    assert_eq!(names(&page), "F♯4 C𝄪4 r:192");
}

#[test]
fn shift_and_a_letter_add_to_the_chord_and_begin_note_input_after_it() {
    use ChartViewAction as A;
    let mut page = Page::new(&["C:44 D:44 E:44 F:44"]);
    page.click("note:1.0.96.0", PLAIN);
    assert_eq!(page.run(A::AddToChord { letter: 'F' }), 1);
    assert_eq!(page.bar(1), "C4:96 D4+F4:96 E4:96 F4:96");
    {
        let context = page.context.borrow();
        assert!(context.input.mode().is_input() && context.editing.typing.is_none());
    }
    page.run(A::ChartLetter { letter: 'G' });
    assert_eq!(page.bar(1), "C4:96 D4+F4:96 G4:96 F4:96");
}

#[test]
fn a_bar_is_repeated_after_itself_and_again() {
    let mut page = Page::new(&["C:44 r4 E:42", "r1", "r1"]);
    page.down(Point { x: 150.0, y: 101.0 }, PLAIN);
    page.up(Point { x: 150.0, y: 101.0 });
    assert_eq!(page.context.borrow().editing.selected, Selected::Bar(1));
    for bar in [2, 3] {
        assert_eq!(page.run(ChartViewAction::RepeatNote), 1);
        assert_eq!(page.bar(bar), "C4:96 r:96 E4:192");
        assert_eq!(page.picked(), [0, 96, 192].map(|tick| format!("{bar}.{tick}")));
    }
}

#[test]
fn shift_on_a_bar_takes_from_the_note_selected_to_the_bar_s_end() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44", "r1", "G:42 A:42"]);
    let shifted = |page: &mut Page, x: f64| {
        page.down(Point { x, y: 101.0 }, SHIFT);
        page.up(Point { x, y: 101.0 });
    };
    page.click("note:1.0.192.0", PLAIN);
    shifted(&mut page, 550.0);
    assert_eq!(page.picked(), ["1.192", "1.288", "2.0"]);
    page.click("note:3.0.0.0", PLAIN);
    shifted(&mut page, 550.0);
    assert_eq!(page.picked(), ["2.0", "3.0"], "back to the start of one before");
}

#[test]
fn ctrl_left_goes_to_its_own_bar_s_start_first() {
    let mut page = Page::new(&["C:44 D:44 E:44 F:44", "G:44 A:44 B:44 C:44"]);
    page.click("note:2.0.192.0", PLAIN);
    page.run(ChartViewAction::StepChartBar { by: -1 });
    assert_eq!(page.picked(), ["2.0"]);
    page.run(ChartViewAction::StepChartBar { by: -1 });
    assert_eq!(page.picked(), ["1.0"]);
}

#[test]
fn an_arrow_onto_a_chord_takes_its_top_note_and_a_range_all_of_it() {
    use ChartViewAction as A;
    let mut page = Page::new(&["C:44 <E:4 G:4>4 r2"]);
    page.click("note:1.0.0.0", PLAIN);
    page.run(A::StepChart { by: 1 });
    page.run(A::StepPitch { up: true });
    assert_eq!(page.bar(1), "C4:96 E4+G♯4:96 r:192");
    page.click("note:1.0.0.0", PLAIN);
    page.run(A::ExtendChartSelection { by: 1 });
    assert_eq!(page.picked(), ["1.0", "1.96"]);
}

#[test]
fn a_fermata_goes_on_a_rest_and_an_accent_does_not() {
    let mut page = Page::new(&["C:44 r4 E:44 F:44"]);
    page.click("note:1.0.0.0", PLAIN);
    page.run(ChartViewAction::StepChart { by: 1 });
    let accent = ChartViewAction::ToggleChordMark {
        articulation: Articulation::Accent,
    };
    assert_eq!(page.run(accent), 0);
    let fermata = ChartViewAction::ToggleChordMark {
        articulation: Articulation::Fermata,
    };
    assert_eq!(page.run(fermata), 1);
    let line = page.model().score.bars[0].to_melody();
    let held: Vec<bool> = line.split_whitespace().map(|token| token.contains("-fermata")).collect();
    assert_eq!(held.iter().filter(|held| **held).count(), 1, "{line}");
    assert!(
        line.split_whitespace()
            .any(|token| token.starts_with('r') && token.ends_with("-fermata")),
        "{line}"
    );
    assert_eq!(page.run(fermata), 1, "and off again");
    assert!(!page.model().score.bars[0].to_melody().contains("fermata"));
}
