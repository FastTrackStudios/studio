//! What some actions would do, without doing it (`preview.preview_actions`): each
//! tried on a copy of the document as a batch's steps are, what it touched
//! read by comparing the copy before and after, and the copy dropped.
//! Nothing here applies, records or tells anyone anything.
//!
//! Part of [`Engine`] (see the crate's README for what goes where).

pub(crate) mod diff;

use actions::{
    BatchError, Refusal,
    preview::{Preview, PreviewAction, StepEffect, Would},
};
use changes::How;
use project::ProjectState;

use crate::{
    Engine,
    parts::project::{document_actions, engine_action_of},
};

impl Engine {
    /// What `asked` would do to `state`, the document at `revision` (none:
    /// a song that isn't open).
    pub(crate) fn preview(&self, state: ProjectState, revision: Option<u64>, asked: &PreviewAction) -> Preview {
        let PreviewAction::PreviewActions { actions, if_revision } = asked;
        let before = written(&state);
        let mut now = before.clone();
        let mut steps = Vec::new();
        let refused = self.try_each(state, revision, actions, *if_revision, |action, tried| {
            let (simulated, touches) = match tried {
                Some(state) => {
                    let next = written(state);
                    let touches = diff::touched(&now, &next);
                    now = next;
                    (true, touches)
                }
                None => (false, Vec::new()),
            };
            steps.push(StepEffect {
                name: action.name().to_string(),
                effect: action.effect(),
                simulated,
                summary: if simulated { diff::summary(&touches) } else { NOT_TRIED.to_owned() },
                touches,
            });
        });
        // All of it together: what's added and taken away again is neither.
        let touched = diff::touched(&before, &now);
        Preview {
            would: match refused {
                Ok(_) => Would::Apply,
                Err(why) => Would::Refuse(why.into()),
            },
            summary: diff::summary(&touched),
            destroys: touched.into_iter().filter(|thing| thing.how == How::Removed).collect(),
            steps,
            revision,
        }
    }

    /// Each of `actions` tried on `state`, what each leaves told to `did`
    /// (`None`: it isn't an edit of the document), until one is refused.
    pub(super) fn try_each(
        &self,
        mut state: ProjectState,
        revision: Option<u64>,
        actions: &[actions::Action],
        if_revision: Option<u64>,
        mut did: impl FnMut(&actions::Action, Option<&ProjectState>),
    ) -> Result<ProjectState, BatchError> {
        if actions.is_empty() {
            return Err(BatchError::Empty);
        }
        if actions.len() > actions::MAX_BATCH {
            return Err(BatchError::TooMany { count: actions.len() });
        }
        let before = if_revision.map(|_| state.clone());
        for (step, action) in actions.iter().enumerate() {
            let refused = |why: Refusal| BatchError::Refused { step, why: Box::new(why) };
            // Worked out on the song as the steps before it left it.
            if let actions::Action::EffectSettings(asked) = action {
                let worked_out = self.settings_set(&state, asked).map_err(refused)?;
                state = state.apply_all(&worked_out.actions).map_err(|why| refused(why.into()))?;
                did(action, Some(&state));
                continue;
            }
            if !action.is_document_edit() {
                did(action, None);
                continue;
            }
            let Some(edit) = engine_action_of(action) else {
                did(action, None);
                continue;
            };
            self.check_effects(&state.effects, action).map_err(refused)?;
            let mine = document_actions(&self.parts(), &state, &edit).map_err(|why| refused(why.into()))?;
            state = state.apply_all(&mine).map_err(|why| refused(why.into()))?;
            did(action, Some(&state));
        }
        if let (Some(expected), Some(now), Some(before)) = (if_revision, revision, &before) {
            self.unless_changed_since(expected, now, before, &state)?;
        }
        Ok(state)
    }
}

/// What a step that isn't an edit of the document says.
const NOT_TRIED: &str = "not tried: it isn't an edit of the document, so what it does shows only when it runs";

pub(super) fn written(state: &ProjectState) -> serde_json::Value {
    serde_json::to_value(state).expect("our own values serialize")
}
