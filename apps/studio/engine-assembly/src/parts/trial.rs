//! Trial changes: a list of edits tried on a private copy of the song, for
//! a comparison (`listen.compare`), a render (`listen.render_mix`) or an
//! export (`listen.start_bounce`) that has them. The song, its history and
//! what plays have nothing of it; the same list given to a batch makes it
//! the song's, as one step.
//!
//! Part of [`Engine`] (see the crate's README for what goes where).

#[allow(unused_imports)]
use crate::*;

use action_call::Call;
use actions::Action;

/// The chain edits a trial may make, beside the mixer's and the routing's.
const ON_A_CHAIN: [&str; 8] = [
    "effects.add_block",
    "effects.remove_block",
    "effects.move_block",
    "effects.bypass_block",
    "effects.set_block_parameter",
    "effects.set_block_wet",
    "effects.edit_block",
    "effect_settings.set_effect_settings",
];

/// Whether `action` may be tried: someone who can only listen must never
/// bring in a file, a saved state or a plug-in that isn't our own by it.
fn may_be_tried(action: &Action) -> Result<(), String> {
    let name = action.name();
    if matches!(name.contract, "mixer" | "routing") {
        return Ok(());
    }
    if !ON_A_CHAIN.contains(&name.to_string().as_str()) {
        return Err(format!(
            "{name} can't be tried on a copy: use mixer or routing edits, or {}",
            ON_A_CHAIN.join(", ")
        ));
    }
    let Action::Effects(edit) = action else { return Ok(()) };
    let signal::ChainAction::AddBlock { block, .. } = &edit.action else {
        return Ok(());
    };
    let is_own = matches!(block.kind, signal::BlockKind::Signal(_)) && !project_graph::sampled(block);
    if is_own && block.asset.is_none() && block.state.is_none() && block.fallback.is_none() {
        Ok(())
    } else {
        Err(format!(
            "{} can't be added on a copy: only one of our own effects, without a file or a saved state",
            block.shown_name()
        ))
    }
}

impl Engine {
    /// `song` with `change` done to it, in order. `song` itself isn't touched.
    ///
    /// # Errors
    /// One of them isn't an action, may not be tried, or is refused: why.
    pub(crate) fn tried_on(&self, song: &ProjectState, change: Vec<Call>) -> Result<ProjectState, String> {
        if change.is_empty() {
            return Ok(song.clone());
        }
        let actions = change
            .into_iter()
            .map(Action::from_call)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|why| why.to_string())?;
        actions.iter().try_for_each(may_be_tried)?;
        let mut all_tried = true;
        let tried = self
            .try_each(song.clone(), None, &actions, None, |_, state| all_tried &= state.is_some())
            .map_err(|why| why.to_string())?;
        if all_tried {
            Ok(tried)
        } else {
            Err("a change could not be tried on the copy".into())
        }
    }

    /// `action` answered, when it renders with trial changes or with the
    /// mastering section: `mixdown`'s
    /// song frozen now, with them, through a render engine of its own. None
    /// when it's any other.
    pub(crate) fn listen_to_trial(
        &self,
        mixdown: &crate::mixdown::EngineMixdown,
        action: &render::ListenAction,
    ) -> Option<Result<serde_json::Value, render::ListenError>> {
        use render::{ListenAction as A, ListenError};
        let (A::RenderMix(asked) | A::StartRender(asked)) = action else {
            return None;
        };
        let is_mastered = asked.request.mastering;
        if asked.change.is_empty() && !is_mastered {
            return None;
        }
        let mut song = mixdown.as_it_is();
        song.state = match self.tried_on(&song.state, asked.change.clone()) {
            Ok(state) => state,
            Err(why) => return Some(Err(ListenError::Failed { why })),
        };
        if is_mastered {
            song = match song.mastered() {
                Ok(song) => song,
                Err(why) => return Some(Err(ListenError::Failed { why })),
            };
        }
        let listening: render::ListeningRef = Arc::new(Traced(self.trials.on(Arc::new(song))));
        Some(crate::parts::render::listen_with(&listening, action.clone()))
    }
}
