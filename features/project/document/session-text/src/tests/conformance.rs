//! The text against the contract's own suite: a holder of the project that
//! records every project it's been in runs `project-conformance`, and each
//! of those projects must come back whole through the text. What the text
//! doesn't write fails here; a new contract's actions, once in the suite,
//! are checked without a line changed here.

use std::sync::{Arc, Mutex, PoisonError};

use crate::{from_text, import, to_text};
use project::{HistoryAction, Project, ProjectAction, ProjectError, ProjectRefusal, ProjectState};

/// The project as plain values, with undo, and every state it's been in.
#[derive(Clone, Default)]
struct Recorder {
    inner: Arc<Mutex<Recorded>>,
}

#[derive(Default)]
struct Recorded {
    now: ProjectState,
    undo: Vec<ProjectState>,
    redo: Vec<ProjectState>,
    seen: Vec<ProjectState>,
    /// While a group is open: how many undo steps there were when it began.
    group: Option<usize>,
}

impl Project for Recorder {
    fn execute(&self, action: ProjectAction) -> Result<(), ProjectError> {
        self.execute_all(vec![action])
    }

    fn execute_all(&self, actions: Vec<ProjectAction>) -> Result<(), ProjectError> {
        let mut recorded = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let recorded = &mut *recorded;
        match actions.as_slice() {
            [ProjectAction::History(HistoryAction::Undo)] => {
                let back = recorded.undo.pop().ok_or(ProjectRefusal::NothingToUndo)?;
                recorded.redo.push(std::mem::replace(&mut recorded.now, back));
            }
            [ProjectAction::History(HistoryAction::Redo)] => {
                let again = recorded.redo.pop().ok_or(ProjectRefusal::NothingToRedo)?;
                recorded.undo.push(std::mem::replace(&mut recorded.now, again));
            }
            _ if actions.iter().any(|action| matches!(action, ProjectAction::History(_))) => {
                return Err(ProjectRefusal::NothingToUndo.into());
            }
            _ => {
                let next = recorded.now.apply_all(&actions)?;
                recorded.undo.push(std::mem::replace(&mut recorded.now, next));
                recorded.redo.clear();
            }
        }
        recorded.seen.push(recorded.now.clone());
        Ok(())
    }

    fn state(&self) -> ProjectState {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner).now.clone()
    }

    fn prepare_batch(&self, _actions: Vec<ProjectAction>) -> Option<project::ProjectState> {
        None
    }

    fn remember_as(&self, _owner: u64) {}

    fn steps(&self, _offset: usize, _limit: usize) -> project::SharedSteps {
        project::SharedSteps::default()
    }

    fn skipped(&self) -> Option<project::Skipped> {
        None
    }

    fn take_replaced(&self) -> Vec<project::Replaced> {
        Vec::new()
    }

    fn step_view(&self) -> Option<project::StepView> {
        None
    }

    fn latest(&self) -> project::Latest {
        project::Latest::now(self.state())
    }

    fn begin_named_group(&self, name: &str) {
        let _ = name;
        self.begin_group();
    }

    fn begin_group(&self) {
        let mut recorded = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if recorded.group.is_none() {
            recorded.group = Some(recorded.undo.len());
        }
    }

    fn end_group(&self) {
        let mut recorded = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        // The steps since it began are one: the state before the first.
        if let Some(began) = recorded.group.take()
            && recorded.undo.len() > began + 1
        {
            recorded.undo.truncate(began + 1);
        }
    }
}

/// The recorder keeps the contract's promises, so what it records is what
/// any holder of the project goes through.
mod recorder_promises {
    project_conformance::suite!(crate::tests::conformance::Recorder::default);
}

/// Every project the suite's actions pass through (comping and takes
/// among them) is kept by the text whole, and the import between each and
/// the next lands exactly.
#[test]
fn every_state_the_conformance_suite_reaches_is_kept_by_the_text() {
    let recorder = Recorder::default();
    project_conformance::every_action_does_what_the_rule_says({
        let recorder = recorder.clone();
        move || recorder.clone()
    });
    let states = recorder.inner.lock().unwrap_or_else(PoisonError::into_inner).seen.clone();
    assert!(states.len() > 30, "the suite ran through {} states", states.len());
    assert!(states.iter().any(|state| !state.compings.all().is_empty()), "comping is among them");
    assert!(
        states
            .iter()
            .any(|state| state.items.all().iter().any(|item| !item.takes.is_empty())),
        "takes are among them"
    );
    assert!(
        states
            .iter()
            .any(|state| state.mix_variants.all().any(|(_, group)| group.audition.is_some())),
        "an audition is among them"
    );
    for (n, state) in states.iter().enumerate() {
        let text = to_text(state);
        assert_eq!(
            from_text(&text).map(|read| no_audition(&read)),
            Ok(no_audition(state)),
            "state {n} isn't kept whole:\n{text}"
        );
    }
    for pair in states.windows(2) {
        let actions = import(&to_text(&pair[1]), &pair[0]).expect("the text reads");
        let landed = pair[0].apply_all(&actions).map(|state| no_audition(&state));
        assert_eq!(landed, Ok(no_audition(&pair[1])), "{actions:?}");
    }
}

/// The state without a mix variant audition in progress: what the text
/// doesn't write (it's put back on open, and an import leaves it running).
fn no_audition(state: &ProjectState) -> ProjectState {
    let mut state = state.clone();
    let groups = state.mix_variants.all().map(|(id, group)| {
        let mut group = group.clone();
        group.audition = None;
        (id, group)
    });
    state.mix_variants = mix_variants::MixVariants::from_parts(groups.collect::<Vec<_>>(), state.mix_variants.active);
    state
}
