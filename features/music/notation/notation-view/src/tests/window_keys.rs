//! The chart's keys run by a window's keymap: a `chart_view` action
//! reaches the chart shown, does what its key does there, and is refused
//! when no chart is shown.

use std::cell::RefCell;
use std::rc::Rc;

use chart::{ChartAction, ChartPage, ChartViewAction as A};
use keyflow_lang::edit::Mode;

use crate::WindowKeys;
use crate::gesture::{Editing, Selected};
use crate::modes::Model;
use crate::tools::{Context, run};

const CHART: &str = "S\n120bpm 4/4\n\nVS 4\nG\nD\nEm\nC\n";

fn page() -> ChartPage {
    let bar = |number| chart::PageBar {
        number,
        meter: (4, 4),
        ..chart::PageBar::default()
    };
    ChartPage {
        sections: vec![chart::PageSection {
            name: "Verse".into(),
            bars: (1..=4).map(bar).collect(),
        }],
        ..ChartPage::default()
    }
}

fn context() -> Context {
    Context {
        page: page(),
        model: Some(Rc::new(Model::read(CHART).expect("reads"))),
        ..Context::default()
    }
}

#[test]
fn an_action_runs_on_the_chart_shown_and_is_refused_with_none() {
    let keys = WindowKeys::default();
    assert!(keys.run(A::InsertBar).is_err(), "no chart shown");
    assert!(!keys.is_editing());
    let ran = Rc::new(RefCell::new(Vec::new()));
    let into = ran.clone();
    let serving: Rc<dyn Fn(A)> = Rc::new(move |action| into.borrow_mut().push(action));
    let selecting: Rc<dyn Fn(Selected)> = Rc::new(|_| {});
    let typed = Rc::new(RefCell::new(String::new()));
    let into_typed = typed.clone();
    let typing: crate::TypeKey = Rc::new(move |name: &str, _| {
        into_typed.borrow_mut().push_str(name);
        true
    });
    assert!(!keys.type_key("x", crate::keys::Held::default()), "no chart shown: nothing typed");
    keys.serve(
        &serving,
        &selecting,
        &typing,
        &(Rc::new(|_: i32, _: bool| {}) as Rc<dyn Fn(i32, bool)>),
        &(Rc::new(|_: &crate::Renumbered<'_'>| {}) as crate::Renumber),
        true,
    );
    assert!(keys.is_editing());
    assert!(keys.type_key("C", crate::keys::Held::default()), "a field open takes a key");
    assert_eq!(*typed.borrow(), "C");
    keys.run(A::StepChart { by: 1 }).expect("a chart is shown");
    assert_eq!(*ran.borrow(), vec![A::StepChart { by: 1 }]);
    keys.select(Selected::Bar(2)).expect("a chart is shown to select on");
    keys.leave(&serving);
    assert!(keys.run(A::InsertBar).is_err(), "the chart gone");
    assert!(keys.select(Selected::Bar(2)).is_err(), "nothing to select on");
}

#[test]
fn a_note_input_action_enters_its_mode_from_the_selection_and_a_letter_writes_a_note() {
    let mut context = context();
    context.editing = Editing {
        selected: Selected::Bar(2),
        typing: None,
    };
    assert_eq!(run(&mut context, A::NoteInputByName), None);
    assert_eq!(context.input.mode(), Mode::NoteName);
    assert_eq!(context.input.state.cursor.bar, 1, "from the bar selected");
    assert!(matches!(
        run(&mut context, A::ChartLetter { letter: 'A' }),
        Some(ChartAction::SetChartText { .. })
    ));
    assert_eq!(run(&mut context, A::LeaveChartInput), None);
    assert_eq!(context.input.mode(), Mode::Normal);
}

#[test]
fn in_normal_mode_actions_move_the_selection_or_edit_the_bar() {
    let mut context = context();
    context.editing = Editing {
        selected: Selected::Beat { bar: 1, beat: 4 },
        typing: None,
    };
    assert_eq!(run(&mut context, A::StepChart { by: 1 }), None);
    assert_eq!(context.editing.selected, Selected::Beat { bar: 2, beat: 1 }, "across the barline");
    assert_eq!(run(&mut context, A::InsertBar), Some(ChartAction::AddBar { after: 2 }));
    assert_eq!(context.editing.selected, Selected::Bar(3));
    assert_eq!(run(&mut context, A::ChartRemoveBar), Some(ChartAction::RemoveBar { bar: 3 }));
    context.editing = Editing {
        selected: Selected::Beat { bar: 1, beat: 1 },
        typing: None,
    };
    assert_eq!(run(&mut context, A::ChartLetter { letter: 'e' }), None);
    assert_eq!(
        context.editing.typing.as_ref().map(|typed| typed.text.as_str()),
        Some("E"),
        "a chord symbol begun"
    );
}

#[test]
fn with_nothing_selected_an_arrow_takes_the_first_beat_or_the_last_bar() {
    let mut context = context();
    assert_eq!(run(&mut context, A::StepChart { by: 1 }), None);
    assert_eq!(context.editing.selected, Selected::Beat { bar: 1, beat: 1 });
    context.editing = Editing::default();
    assert_eq!(run(&mut context, A::StepChartBar { by: -1 }), None);
    assert_eq!(context.editing.selected, Selected::Beat { bar: 4, beat: 1 });
    context.page = ChartPage::default();
    context.editing = Editing::default();
    assert_eq!(run(&mut context, A::StepChart { by: 1 }), None);
    assert_eq!(context.editing.selected, Selected::Nothing, "no bars: nothing to take");
}
