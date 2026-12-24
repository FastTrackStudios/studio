use std::cell::RefCell;
use std::rc::Rc;

use keyflow_lang::edit::{Slot, TICKS_PER_WHOLE};
use tool::{Anchor, Button, Input, Out, Tool, Value as Field};

use super::*;
use crate::modes::Model;
use crate::tools::{self, ChartTool, Shared};

const CHART: &str = "S\n120bpm 4/4\n\nVS 3\nC#7 // F#/A# //\nG\nEm\n";

fn page() -> Shared {
    let context = Shared::default();
    context.borrow_mut().model = Some(Rc::new(Model::read(CHART).expect("reads")));
    context
}

fn read(context: &RefCell<Context>, edit: Option<ChartAction>) -> usize {
    let Some(ChartAction::SetChartText { text }) = edit else { return 0 };
    context.borrow_mut().model = Some(Rc::new(Model::read(&text).expect("what's written reads")));
    1
}

/// `action` with beat `beat` of bar `bar` selected: the edits it makes.
fn on(context: &RefCell<Context>, bar: u32, beat: u32, action: ChartViewAction) -> usize {
    context.borrow_mut().editing.selected = Selected::Beat { bar, beat };
    let edit = tools::run(&mut context.borrow_mut(), action);
    read(context, edit)
}

/// Bar `bar`'s chord symbols and their beats.
fn chords(context: &RefCell<Context>, bar: usize) -> String {
    let model = context.borrow().model.clone().expect("a model");
    let line = &model.score.chords[bar - 1];
    let named = line
        .starts()
        .into_iter()
        .zip(&line.events)
        .filter_map(|(tick, event)| match &event.slot {
            Slot::Chord(token) => Some(format!("{token}@{}", tick * 4 / TICKS_PER_WHOLE + 1)),
            _ => None,
        });
    named.collect::<Vec<_>>().join(" ")
}

#[test]
fn a_chord_symbol_is_copied_pasted_and_cut_alone() {
    use ChartViewAction as A;
    let context = page();
    assert_eq!(on(&context, 1, 3, A::ChartCopy), 0);
    assert_eq!(context.borrow().said.as_deref(), Some("F#/A# copied"));
    assert_eq!(on(&context, 2, 3, A::ChartPaste), 1);
    assert_eq!(chords(&context, 2), "G@1 F#/A#@3");
    assert_eq!(on(&context, 1, 3, A::ChartCut), 1);
    assert_eq!(chords(&context, 1), "C#7@1", "the one before carries on");
    assert_eq!(on(&context, 1, 1, A::ChartCut), 1);
    assert_eq!(chords(&context, 1), "");
    assert_eq!(on(&context, 3, 1, A::ChartPaste), 1);
    assert_eq!(chords(&context, 3), "C#7@1", "what was cut last, in the place of the one there");
    assert_eq!(on(&context, 3, 1, A::ChartCut), 1);
    assert_eq!(chords(&context, 3), "F#/A#@1", "the bar before's carries on");
}

#[test]
fn j_respells_the_chord_symbol_selected_and_back() {
    let context = page();
    assert_eq!(on(&context, 1, 1, ChartViewAction::RespellNote), 1);
    assert_eq!(on(&context, 1, 3, ChartViewAction::RespellNote), 1);
    assert_eq!(chords(&context, 1), "Db7@1 Gb/Bb@3");
    assert_eq!(on(&context, 1, 1, ChartViewAction::RespellNote), 1);
    assert_eq!(chords(&context, 1), "C#7@1 Gb/Bb@3");
    assert_eq!(on(&context, 3, 1, ChartViewAction::RespellNote), 0);
    assert!(context.borrow().said.as_deref().is_some_and(|said| said.contains("no other name")));
}

/// Three bars side by side, 400 wide, a slot a beat, and bar 1's second
/// chord over its beat.
fn geometry() -> Geometry {
    let mut anchors = Vec::new();
    for bar in 1..=3_u32 {
        let left = f64::from(bar - 1) * 400.0;
        let number = Field::Num(f64::from(bar));
        let staff = Rect {
            x: left,
            y: 100.0,
            w: 400.0,
            h: 40.0,
        };
        anchors.push(Anchor::new(format!("bar:{bar}").as_str(), "bar", staff).with("number", number.clone()));
        for beat in 0..4_u32 {
            let slot = Rect {
                x: left + f64::from(beat) * 100.0,
                w: 100.0,
                ..staff
            };
            let slot = Anchor::new(format!("beat:{bar}.{}", beat * 480).as_str(), "beat", slot).with("bar", number.clone());
            anchors.push(
                slot.with("tick", Field::Num(f64::from(beat * 480)))
                    .with("beat", Field::Num(f64::from(beat + 1))),
            );
        }
    }
    let chord = Anchor::new(
        "chord:1.960",
        "chord",
        Rect {
            x: 200.0,
            y: 70.0,
            w: 40.0,
            h: 16.0,
        },
    )
    .with("bar", Field::Num(1.0));
    anchors.push(chord.with("tick", Field::Num(960.0)).with("beat", Field::Num(3.0)));
    Geometry {
        view: "keyflow".into(),
        anchors,
        ..Geometry::default()
    }
}

#[test]
fn a_chord_symbol_dragged_to_another_beat_is_moved_there_in_one_edit() {
    let (context, geometry) = (page(), geometry());
    let mut tool = ChartTool::new(context.clone());
    let from = Point { x: 210.0, y: 78.0 };
    let mut drag = |to: Point| {
        let anchors = geometry.at(from).into_iter().map(|a| a.id.to_string()).collect();
        let press = Input::Press {
            at: from,
            mark: None,
            anchors,
            held: tool::Held::default(),
            button: Button::Left,
            clicks: 1,
        };
        tool.input(&geometry, &press);
        match tool.input(
            &geometry,
            &Input::Release {
                at: to,
                held: tool::Held::default(),
            },
        ) {
            Out::Commit(actions) => actions,
            _ => Vec::new(),
        }
    };
    assert!(drag(Point { x: 214.0, y: 78.0 }).is_empty(), "a click");
    let edits = drag(Point { x: 520.0, y: 75.0 });
    assert_eq!(edits.len(), 1);
    assert_eq!(read(&context, edits.into_iter().next()), 1);
    assert_eq!((chords(&context, 1), chords(&context, 2)), ("C#7@1".into(), "G@1 F#/A#@2".into()));
    assert_eq!(context.borrow().editing.selected, Selected::Beat { bar: 2, beat: 2 });
}

#[test]
fn what_is_copied_from_a_part_is_the_chart_as_its_written() {
    let context = page();
    let part = CHART.replace("C#7", "D#7").replace("F#/A#", "G#/B#");
    let written = context.borrow().model.clone();
    context.borrow_mut().written = written;
    context.borrow_mut().model = Some(Rc::new(Model::read(&part).expect("reads")));
    assert_eq!(on(&context, 1, 3, ChartViewAction::ChartCopy), 0);
    assert_eq!(context.borrow().said.as_deref(), Some("F#/A# copied"));
}
