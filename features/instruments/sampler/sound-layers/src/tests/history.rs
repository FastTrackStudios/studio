use super::{KICK, SHELL, kit};
use crate::{Action, Gesture, History, LayerChange, LayerId, STEPS};

fn level(level_db: f32) -> Action {
    Action::SetLayer {
        layer: SHELL,
        change: LayerChange::LevelDb(level_db),
    }
}

fn heard(history: &History) -> f32 {
    history.now().layer(SHELL).expect("the shell").1.settings.level_db
}

#[test]
fn undo_goes_back_step_by_step_and_redo_forward_again() {
    let mut history = History::new(kit());
    assert!(!history.can_undo() && !history.can_redo() && !history.undo() && !history.redo());
    history.apply(&level(-3.0), None).expect("a level");
    let quieter = history.now().clone();
    history.apply(&Action::RemovePart { part: KICK }, None).expect("the kick is there");
    let without = history.now().clone();
    assert!(history.undo());
    assert_eq!(history.now(), &quieter);
    assert!(history.undo());
    assert_eq!(history.now(), &kit());
    assert!(!history.undo());
    assert!(history.redo() && history.redo() && !history.redo());
    assert_eq!(history.now(), &without);
}

#[test]
fn one_drag_is_one_step() {
    let mut history = History::new(kit());
    for step in 1..=50u8 {
        history.apply(&level(-f32::from(step) / 10.0), Some(Gesture(1))).expect("a level");
    }
    history.apply(&level(-9.0), Some(Gesture(2))).expect("a level");
    assert!(history.undo());
    assert_eq!(heard(&history), -5.0);
    assert!(history.undo());
    assert_eq!(history.now(), &kit());
}

#[test]
fn a_drag_after_an_undo_is_a_step_of_its_own() {
    let mut history = History::new(kit());
    history.apply(&level(-1.0), Some(Gesture(1))).expect("a level");
    history.undo();
    history.apply(&level(-2.0), Some(Gesture(1))).expect("a level");
    assert!(history.undo());
    assert_eq!(heard(&history), 0.0);
}

#[test]
fn an_edit_ends_what_could_be_redone_and_a_refusal_or_no_change_does_not() {
    let mut history = History::new(kit());
    history.apply(&level(-1.0), None).expect("a level");
    history.undo();
    assert_eq!(history.apply(&level(0.0), None), Ok(false));
    history
        .apply(&Action::RemoveLayer { layer: LayerId(90) }, None)
        .expect_err("no such layer");
    assert!(history.can_redo() && !history.can_undo());
    history.apply(&level(-2.0), None).expect("a level");
    assert!(!history.can_redo());
}

#[test]
fn it_remembers_so_many_steps_and_forgets_the_oldest() {
    let mut history = History::new(kit());
    for step in 0..STEPS + 5 {
        history
            .apply(&level(if step % 2 == 0 { -1.0 } else { 0.0 }), None)
            .expect("a level");
    }
    let steps = core::iter::from_fn(|| history.undo().then_some(())).count();
    assert_eq!(steps, STEPS);
}
