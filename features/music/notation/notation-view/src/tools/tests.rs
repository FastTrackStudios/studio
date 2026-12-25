use chart::{PageBar, PageSection, Push, Slot, SlotKind};
use tool::{Anchor, Point};

use super::*;

fn bar(number: u32, slots: Vec<Slot>) -> PageBar {
    PageBar {
        number,
        meter: (4, 4),
        slots,
        ..PageBar::default()
    }
}

fn slot(at: u32, symbol: &str) -> Slot {
    Slot {
        at,
        length: chart::TICKS_PER_WHOLE / 4,
        kind: SlotKind::Chord {
            symbol: symbol.into(),
            pushed: None,
        },
    }
}

/// Two sections: a verse of bars 1 and 2, a chorus of bar 3.
fn page() -> ChartPage {
    ChartPage {
        title: "Song".into(),
        meter: (4, 4),
        sections: vec![
            PageSection {
                name: "Verse".into(),
                bars: vec![
                    bar(1, vec![slot(0, "G")]),
                    bar(2, vec![slot(0, "C"), slot(chart::TICKS_PER_WHOLE / 2, "D")]),
                ],
            },
            PageSection {
                name: "Chorus".into(),
                bars: vec![bar(3, vec![slot(0, "Em")])],
            },
        ],
        ..ChartPage::default()
    }
}

fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, w, h }
}

/// Published in the order the engraving publishes (bars and their beats,
/// then chords and labels), so `at` finds a chord over its beat over its bar.
fn geometry() -> Geometry {
    Geometry {
        view: "keyflow".into(),
        anchors: vec![
            Anchor::new("bar:2", "bar", r(100.0, 0.0, 100.0, 40.0)).with("number", Value::Num(2.0)),
            Anchor::new("beat:2.0", "beat", r(100.0, 0.0, 50.0, 40.0))
                .inside("bar:2")
                .with("bar", Value::Num(2.0))
                .with("tick", Value::Num(0.0))
                .with("beat", Value::Num(1.0)),
            Anchor::new("beat:2.960", "beat", r(150.0, 0.0, 50.0, 40.0))
                .inside("bar:2")
                .with("bar", Value::Num(2.0))
                .with("tick", Value::Num(960.0))
                .with("beat", Value::Num(3.0)),
            Anchor::new("bar:3", "bar", r(200.0, 0.0, 100.0, 40.0)).with("number", Value::Num(3.0)),
            Anchor::new("chord:2.960", "chord", r(150.0, -20.0, 20.0, 15.0))
                .inside("bar:2")
                .with("bar", Value::Num(2.0))
                .with("beat", Value::Num(3.0)),
            Anchor::new("section:1", "section", r(0.0, 0.0, 40.0, 20.0)).with("section", Value::Num(1.0)),
            Anchor::new("section:2", "section", r(0.0, 60.0, 40.0, 20.0)).with("section", Value::Num(2.0)),
        ],
        ..Geometry::default()
    }
}

fn shared() -> Shared {
    Rc::new(RefCell::new(Context {
        page: page(),
        ..Context::default()
    }))
}

fn press(at: Point, geometry: &Geometry) -> Input {
    Input::Press {
        at,
        mark: None,
        anchors: geometry.at(at).into_iter().map(|a| a.id.to_string()).collect(),
        held: tool::Held::default(),
        button: tool::Button::Left,
        clicks: 1,
    }
}

fn key(name: &str) -> Input {
    Input::Key {
        name: name.into(),
        held: tool::Held::default(),
    }
}

/// The interface's rig: a press on the chord on beat 3 of bar 2, then `'`
/// commits a push there.
struct Rig {
    tool: ChartTool,
}

impl tool_conformance::Rig for Rig {
    type Tool = ChartTool;

    fn tool(&mut self) -> &mut ChartTool {
        &mut self.tool
    }

    fn geometry(&self) -> Geometry {
        geometry()
    }

    fn start(&self) -> Vec<Input> {
        vec![press(Point { x: 155.0, y: -15.0 }, &geometry())]
    }

    fn finish(&self) -> Input {
        key("'")
    }
}

fn rig() -> Rig {
    Rig {
        tool: ChartTool::new(shared()),
    }
}

tool_conformance::suite!(rig);

#[test]
fn a_press_on_a_slash_selects_its_beat() {
    let slash = Anchor::new("note:2.0.960.0", "note", r(150.0, 0.0, 12.0, 40.0))
        .inside("bar:2")
        .with("bar", Value::Num(2.0))
        .with("tick", Value::Num(960.0))
        .with("beat", Value::Num(3.0));
    let mut geometry = geometry();
    geometry.anchors.push(slash);
    assert_eq!(
        gesture::picked(&geometry, &["note:2.0.960.0", "beat:2.960", "bar:2"]),
        Selected::Beat { bar: 2, beat: 3 }
    );
}

#[test]
fn a_press_selects_and_the_tool_keeps_the_input() {
    let context = shared();
    let mut tool = ChartTool::new(context.clone());
    let out = tool.input(&geometry(), &press(Point { x: 155.0, y: -15.0 }, &geometry()));
    assert_eq!(out, Out::Nothing, "a selection writes nothing");
    assert_eq!(context.borrow().editing.selected, Selected::Beat { bar: 2, beat: 3 });
    let marks = tool.marks(&geometry());
    assert!(
        marks
            .iter()
            .any(|m| m.page == "notation.selection" && m.rect == r(100.0, 0.0, 100.0, 40.0)),
        "the bar selected: {marks:?}"
    );
    assert!(marks.iter().any(|m| m.page == "notation.caret"), "a caret at the beat");
}

#[test]
fn a_chord_typed_after_a_press_is_committed_and_the_next_keys_still_arrive() {
    let context = shared();
    let mut tool = ChartTool::new(context.clone());
    tool.input(&geometry(), &press(Point { x: 155.0, y: -15.0 }, &geometry()));
    for k in ["A", "m"] {
        assert_eq!(tool.input(&geometry(), &key(k)), Out::Nothing, "typing writes nothing yet");
    }
    assert!(
        tool.marks(&geometry())
            .iter()
            .any(|m| m.page == "notation.typing" && m.fields.contains(&("typed".into(), Value::Text("Am▏".into()))))
    );
    assert_eq!(
        tool.input(&geometry(), &key("Enter")),
        Out::Commit(vec![ChartAction::SetChord {
            bar: 2,
            beat: 3,
            chord: "Am".into()
        }])
    );
    // Armed, the tool has the next key after a commit too.
    assert_eq!(
        tool.input(&geometry(), &key("'")),
        Out::Commit(vec![ChartAction::SetPush {
            bar: 2,
            beat: 3,
            pushed: true,
            by: Push::Eighth
        }])
    );
}

#[test]
fn a_section_label_dropped_on_another_s_commits_the_move() {
    let mut tool = ChartTool::new(shared());
    tool.input(&geometry(), &press(Point { x: 10.0, y: 70.0 }, &geometry()));
    let out = tool.input(
        &geometry(),
        &Input::Release {
            at: Point { x: 10.0, y: 10.0 },
            held: tool::Held::default(),
        },
    );
    assert_eq!(out, Out::Commit(vec![ChartAction::MoveSection { section: 2, to: 1 }]));
    let mut tool = ChartTool::new(shared());
    tool.input(&geometry(), &press(Point { x: 10.0, y: 70.0 }, &geometry()));
    assert_eq!(
        tool.input(
            &geometry(),
            &Input::Release {
                at: Point { x: 10.0, y: 70.0 },
                held: tool::Held::default()
            }
        ),
        Out::Nothing,
        "let go on itself: still selected, nothing written"
    );
}

#[test]
fn cancel_clears_the_selection_and_says_so() {
    let context = shared();
    let mut tool = ChartTool::new(context.clone());
    tool.input(&geometry(), &press(Point { x: 155.0, y: -15.0 }, &geometry()));
    assert_eq!(tool.input(&geometry(), &Input::Cancel), Out::Cancel);
    assert_eq!(context.borrow().editing, Editing::default());
    assert!(tool.marks(&geometry()).is_empty());
}

#[test]
fn hovering_something_pressable_shows_a_pointer() {
    let mut tool = ChartTool::new(shared());
    let at = Point { x: 155.0, y: -15.0 };
    let hover = Input::Hover {
        at,
        mark: None,
        anchors: geometry().at(at).into_iter().map(|a| a.id.to_string()).collect(),
    };
    assert_eq!(tool.input(&geometry(), &hover), Out::Cursor("pointer".into()));
    assert_eq!(
        tool.input(
            &geometry(),
            &Input::Hover {
                at: Point { x: 900.0, y: 900.0 },
                mark: None,
                anchors: Vec::new()
            }
        ),
        Out::Nothing
    );
}

#[test]
fn the_status_line_says_the_mode_and_the_selection() {
    let context = shared();
    let mut tool = ChartTool::new(context.clone());
    assert_eq!(ChartTool::status(&context.borrow()), "Normal mode · Nothing selected");
    tool.input(&geometry(), &press(Point { x: 155.0, y: -15.0 }, &geometry()));
    assert_eq!(ChartTool::status(&context.borrow()), "Normal mode · 2.3.00");
}

#[test]
fn armed_in_a_host_the_tool_has_every_key_across_its_commits() {
    use tool_host::host::{Host, Raw};
    let context = shared();
    let mut host = Host::new(vec![Box::new(ChartTool::new(context.clone()))], crate::profile());
    assert!(host.arm(ID));
    let geometry = geometry();
    let down = host.input(
        &geometry,
        &Raw::Down {
            at: Point { x: 155.0, y: -15.0 },
            held: tool::Held::default(),
            button: tool::Button::Left,
            clicks: 1,
        },
    );
    assert!(down.commit.is_empty());
    host.input(
        &geometry,
        &Raw::Up {
            at: Point { x: 155.0, y: -15.0 },
            held: tool::Held::default(),
        },
    );
    let mut written = Vec::new();
    for k in ["A", "m", " ", "D", "Enter"] {
        written.extend(
            host.input(
                &geometry,
                &Raw::Key {
                    name: k.into(),
                    held: tool::Held::default(),
                },
            )
            .commit,
        );
    }
    assert_eq!(
        written,
        vec![
            ChartAction::SetChord {
                bar: 2,
                beat: 3,
                chord: "Am".into()
            },
            ChartAction::SetChord {
                bar: 2,
                beat: 4,
                chord: "D".into()
            }
        ]
    );
    assert_eq!(host.armed(), Some(ID), "still armed after its commits");
    host.input(
        &geometry,
        &Raw::Key {
            name: "Escape".into(),
            held: tool::Held::default(),
        },
    );
    assert_eq!(
        context.borrow().editing.selected,
        Selected::Nothing,
        "Escape is the tool's: nothing selected"
    );
    assert_eq!(host.armed(), Some(ID), "and the chart keeps its keys");
}

#[test]
fn what_is_typed_is_kept_by_escape_and_by_a_press_elsewhere() {
    let put = |chord: &str| ChartAction::SetChord {
        bar: 2,
        beat: 1,
        chord: chord.into(),
    };
    let typing = |text: &str| {
        let context = shared();
        context.borrow_mut().editing = gesture::Editing {
            selected: Selected::Beat { bar: 2, beat: 1 },
            typing: gesture::Typing::new(gesture::Entry::Chord, text),
        };
        context
    };
    let context = typing("f7");
    assert_eq!(typed(&mut context.borrow_mut(), "Escape"), Some(put("F7")));
    assert!(context.borrow().editing.typing.is_none());
    // Nothing typed, or what can't be written: out of the field, no edit.
    for nothing in ["", "Hm?"] {
        let context = typing(nothing);
        assert_eq!(typed(&mut context.borrow_mut(), "Escape"), None, "{nothing:?}");
        assert!(context.borrow().editing.typing.is_none(), "{nothing:?}");
    }
    // Pressed on another bar: written, and that bar is what's selected.
    let context = typing("f7");
    let mut tool = ChartTool::new(context.clone());
    let Out::Commit(edits) = tool.input(&geometry(), &press(Point { x: 250.0, y: 20.0 }, &geometry())) else {
        panic!("the chord typed isn't kept")
    };
    assert_eq!(edits, [put("F7")]);
    let context = context.borrow();
    assert_eq!((context.editing.selected.bar(), context.editing.typing.is_none()), (Some(3), true));
}

#[test]
fn a_double_click_on_a_chord_types_it_again() {
    let context = shared();
    let mut tool = ChartTool::new(context.clone());
    let at = Point { x: 155.0, y: -15.0 };
    let anchors = geometry().at(at).into_iter().map(|a| a.id.to_string()).collect();
    tool.input(
        &geometry(),
        &Input::Press {
            at,
            mark: None,
            anchors,
            held: tool::Held::default(),
            button: tool::Button::Left,
            clicks: 2,
        },
    );
    let typing = context.borrow().editing.typing.clone().expect("typing");
    assert_eq!(
        (typing.entry, typing.text.as_str()),
        (gesture::Entry::Chord, "D"),
        "the chord on beat 3 of bar 2"
    );
    tool.input(&geometry(), &key("7"));
    assert_eq!(
        tool.input(&geometry(), &key("Enter")),
        Out::Commit(vec![ChartAction::SetChord {
            bar: 2,
            beat: 3,
            chord: "D7".into()
        }])
    );
}

/// The tool in note input over [`geometry`]'s bars, read from a chart of its own.
fn entering() -> (Shared, ChartTool) {
    let context = shared();
    {
        let mut context = context.borrow_mut();
        context.model = Some(Rc::new(
            Model::read("Song\n#C 120bpm 4/4\n\nVS 4\nr1\nr1\nr1\nr1\n").expect("reads"),
        ));
        context.input.state.mode = Mode::NoteName;
        context.input.state.target = Target::Notes;
    }
    let tool = ChartTool::new(context.clone());
    (context, tool)
}

fn pressed_with(at: Point, button: Button, held: tool::Held) -> Input {
    match press(at, &geometry()) {
        Input::Press {
            at, mark, anchors, clicks, ..
        } => Input::Press {
            at,
            mark,
            anchors,
            clicks,
            held,
            button,
        },
        other => other,
    }
}

#[test]
fn in_note_input_a_click_enters_the_shadow_and_a_right_click_takes_it_away() {
    let (context, mut tool) = entering();
    let (geometry, at) = (geometry(), Point { x: 152.0, y: 20.0 });
    let shadow = context.borrow().shadow(&geometry, at).expect("a note under the pointer");
    assert_eq!((shadow.at.bar, shadow.at.tick, shadow.line), (1, chart::TICKS_PER_WHOLE / 2, 4));
    let Out::Commit(actions) = tool.input(&geometry, &press(at, &geometry)) else {
        panic!("nothing entered")
    };
    let [ChartAction::SetChartText { text }] = actions.as_slice() else {
        panic!("{actions:?}")
    };
    let model = Model::read(text).expect("reads");
    assert_eq!(model.score.bars[1].events[1].pitch().map(|p| p.step()), Some(shadow.step));
    assert_eq!(context.borrow().input.state.selected, Some(shadow.at));
    assert_eq!(
        context.borrow().editing.selected,
        Selected::Beat { bar: 2, beat: 3 },
        "a mark goes on what was entered"
    );
    // Taken away again.
    context.borrow_mut().model = Some(Rc::new(model));
    let Out::Commit(actions) = tool.input(&geometry, &pressed_with(at, Button::Right, tool::Held::default())) else {
        panic!("nothing taken away")
    };
    let [ChartAction::SetChartText { text }] = actions.as_slice() else {
        panic!("{actions:?}")
    };
    assert!(
        Model::read(text).expect("reads").score.bars[1]
            .events
            .iter()
            .all(|e| e.pitch().is_none())
    );
}

#[test]
fn input_begun_on_an_empty_bar_keeps_the_length_chosen_and_on_a_note_takes_its_own() {
    let model = Model::read("Song\n#C 120bpm 4/4\n\nVS 2\nm{ C:42 r2 }\nr1\n").expect("reads");
    let on = |bar| {
        let input = crate::picks::entering(
            &crate::modes::Input::default(),
            Some(&model),
            keyflow_lang::edit::Pick {
                bar,
                tick: 0,
                voice: 0,
                head: None,
            },
        );
        input.state.duration.value
    };
    assert_eq!(on(1), keyflow_lang::edit::Value::Quarter);
    assert_eq!(on(0), keyflow_lang::edit::Value::Half);
}

#[test]
fn an_action_that_needs_a_note_says_so() {
    let context = shared();
    let mut context = context.borrow_mut();
    context.editing.selected = Selected::Beat { bar: 2, beat: 1 };
    let needing = [
        ChartViewAction::ToggleTie,
        ChartViewAction::ToggleDot,
        ChartViewAction::MakeTuplet { notes: 3 },
        ChartViewAction::SetAccidental { by: 1 },
    ];
    for action in needing {
        assert_eq!(run(&mut context, action), None);
        assert_eq!(context.said.as_deref(), Some("Select a note first"), "{action:?}");
    }
    run(&mut context, ChartViewAction::StepChart { by: 1 });
    assert_eq!(context.said, None, "said until the next thing done");
}

#[test]
fn no_note_is_offered_while_chord_symbols_are_entered() {
    let (context, _) = entering();
    let (geometry, on_symbol) = (geometry(), Point { x: 155.0, y: -10.0 });
    context.borrow_mut().input.state.target = Target::Chords;
    assert_eq!(context.borrow().shadow(&geometry, on_symbol), None);
    assert_eq!(
        context.borrow().shadow(&geometry, Point { x: 152.0, y: 20.0 }),
        None,
        "nor over the slashes"
    );
    context.borrow_mut().input.state.target = Target::Notes;
    assert!(
        context.borrow().shadow(&geometry, on_symbol).is_some(),
        "entering notes, a note over the staff"
    );
    context.borrow_mut().input.state.mode = Mode::Normal;
    assert_eq!(
        context.borrow().shadow(&geometry, Point { x: 152.0, y: 20.0 }),
        None,
        "only in note input"
    );
}

/// A press a hair off the lines is on the staff, not on the paper: note
/// input after it would start at bar 1.
#[test]
fn a_press_just_off_the_staff_selects_its_beat() {
    let geometry = geometry();
    let picked = |y| {
        let context = shared();
        ChartTool::new(context.clone()).input(&geometry, &press(Point { x: 160.0, y }, &geometry));
        let selected = context.borrow().editing.selected;
        selected
    };
    assert_eq!(picked(45.0), Selected::Beat { bar: 2, beat: 3 }, "under it");
    assert_eq!(picked(-2.0), Selected::Beat { bar: 2, beat: 3 }, "over it");
    assert_eq!(picked(70.0), Selected::Nothing, "the paper");
}

/// A chord's shape typed: from the one its diagram has, a bad one still
/// there to put right, a good one among the chart's own.
#[test]
fn a_chords_shape_is_typed_over_the_one_found_and_written_among_the_charts_own() {
    let mut context = Context {
        page: page(),
        model: Some(Rc::new(
            Model::read("Song\n#C 120bpm 4/4\n\\frets = \"G 355433\"\n\nVS 3\nG\nC // D //\nEm\n").expect("reads"),
        )),
        ..Context::default()
    };
    let field = |context: &Context| context.editing.typing.clone().map(|typing| (typing.text, typing.selected));
    let on = |bar: u32, beat: u32| gesture::Editing {
        selected: Selected::Beat { bar, beat },
        typing: None,
    };
    context.editing = on(1, 1);
    assert_eq!(run(&mut context, ChartViewAction::TypeFrets), None);
    assert_eq!(field(&context), Some(("355433".into(), true)), "the chart's own");
    context.editing = on(2, 1);
    assert_eq!(run(&mut context, ChartViewAction::TypeFrets), None);
    assert_eq!(field(&context), Some(("x32010".into(), true)), "the one found");
    for key in ["x", "3"] {
        assert_eq!(typed(&mut context, key), None);
    }
    assert_eq!(typed(&mut context, "Enter"), None, "two strings aren't a shape");
    assert!(
        context.said.as_deref().is_some_and(|said| said.contains("6 strings")),
        "{:?}",
        context.said
    );
    for key in ["5", "5", "5", "3"] {
        assert_eq!(typed(&mut context, key), None);
    }
    let header = |field, value: &str| ChartAction::SetHeader {
        field,
        value: value.into(),
    };
    assert_eq!(
        typed(&mut context, "Enter"),
        Some(header(chart::HeaderField::Frets, "G 355433, C x35553"))
    );
    assert_eq!(
        context.more,
        [header(chart::HeaderField::Fretboards, "guitar")],
        "and its diagrams shown"
    );
    assert_eq!(field(&context), None);

    context.editing = on(2, 2);
    assert_eq!(run(&mut context, ChartViewAction::TypeFrets), None);
    assert_eq!((field(&context), context.said.as_deref()), (None, Some("Select a chord first")));
}

#[test]
fn two_chords_run_together_stay_in_the_field_and_are_said() {
    let context = shared();
    let mut context = context.borrow_mut();
    let field = |text: &str| gesture::Editing {
        selected: Selected::Beat { bar: 2, beat: 1 },
        typing: gesture::Typing::new(gesture::Entry::Chord, text),
    };
    context.editing = field("CDm");
    assert_eq!(typed(&mut context, "Enter"), None);
    assert_eq!(context.editing.typing.as_ref().map(|typing| typing.text.as_str()), Some("CDm"));
    assert!(
        context.said.as_deref().is_some_and(|said| said.contains("CDm")),
        "{:?}",
        context.said
    );
}

/// A number's shape is the one for the key its bar is in.
#[test]
fn a_numbers_shape_is_found_in_the_key_of_its_bar() {
    let page = ChartPage {
        sections: vec![PageSection {
            name: "Verse".into(),
            bars: (1..=3).map(|number| bar(number, vec![slot(0, "4")])).collect(),
        }],
        ..page()
    };
    let mut context = Context {
        page,
        model: Some(Rc::new(
            Model::read("Song\n#C 120bpm 4/4\n\\frets = \"4 x33211\"\n\nVS 3\n4\n#G 4\n4\n").expect("reads"),
        )),
        ..Context::default()
    };
    for (bar, shape) in [(1, "x33211"), (2, "x32010")] {
        context.editing = gesture::Editing {
            selected: Selected::Beat { bar, beat: 1 },
            typing: None,
        };
        assert_eq!(run(&mut context, ChartViewAction::TypeFrets), None);
        assert_eq!(
            context.editing.typing.clone().map(|typing| typing.text),
            Some(shape.into()),
            "bar {bar}"
        );
    }
}

#[test]
fn text_is_typed_over_the_start_of_the_bar_it_is_written_from() {
    let on_beat_three = |mode| NoteInput {
        state: keyflow_lang::edit::InputState {
            mode,
            cursor: keyflow_lang::edit::Pos {
                bar: 1,
                tick: keyflow_lang::edit::TICKS_PER_WHOLE / 2,
            },
            ..Default::default()
        },
        typed: String::new(),
    };
    let caret = |mode, full| caret_of(&geometry(), &Editing::default(), &on_beat_three(mode), full).map(|caret| caret.x);
    assert_eq!(
        caret(keyflow_lang::edit::Mode::NoteName, false),
        Some(150.0),
        "a note goes in on the beat"
    );
    assert_eq!(caret(keyflow_lang::edit::Mode::Syntax, false), Some(100.0));
    assert_eq!(caret(keyflow_lang::edit::Mode::Syntax, true), Some(100.0), "a full bar too");
}
