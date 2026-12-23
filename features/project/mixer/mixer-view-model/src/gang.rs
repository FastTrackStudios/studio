//! A strip's gesture with its group: what one press or drag asks for when
//! the strip leads others (`group::Groups::ganged`, the rule), and what
//! each of them shows while a control is held.
//!
//! Every screen's mixer edit goes through [`edit`] on its way out, so a
//! fader moved in the mixer, a mute pressed in the track panel and a key
//! that solos the selected tracks all move the group alike. Held *alone*
//! (the value map's `drag.adjust_alone`, Alt on a button) only the strip
//! itself moves.

use mixer::{MixerAction, StripId};
use project::{ProjectAction, ProjectState};

use crate::Edit;
use crate::hit::Drag;

/// `action` as the project's: with what it does to the tracks that follow
/// the one it moves, when any does and it isn't meant for that one `alone`.
#[must_use]
pub fn action(project: &ProjectState, action: MixerAction, alone: bool) -> ProjectAction {
    let leads = !alone && !project.groups.is_empty() && project.groups.ganged(&project.mixer, &action).len() > 1;
    if leads {
        ProjectAction::Grouped { grouped: action }
    } else {
        action.into()
    }
}

/// `edit` with its group: a mixer's edit as [`action`] has it, any other as
/// it is.
#[must_use]
pub fn edit(project: &ProjectState, edit: Edit, alone: bool) -> Edit {
    match edit {
        Edit::Project(ProjectAction::Mixer(mixed)) => Edit::Project(action(project, mixed, alone)),
        other => other,
    }
}

/// `drag` on strip `id` held at `value`: every strip that shows it move and
/// what each shows, the held one first (stopped where its group stops).
/// Trims aren't grouped.
#[must_use]
pub fn held(project: &ProjectState, id: StripId, drag: Drag, value: f64, alone: bool) -> Vec<(StripId, f64)> {
    let asked = match drag {
        Drag::Volume => MixerAction::SetVolume { id, gain: value },
        Drag::Pan => MixerAction::SetPan { id, pan: value },
        Drag::Width => MixerAction::SetWidth { id, width: value },
        Drag::Trim => return vec![(id, value)],
    };
    if alone {
        return vec![(id, value)];
    }
    let shown = |action: MixerAction| match action {
        MixerAction::SetVolume { id, gain } => Some((id, gain)),
        MixerAction::SetPan { id, pan } => Some((id, pan)),
        MixerAction::SetWidth { id, width } => Some((id, width)),
        _ => None,
    };
    project
        .groups
        .ganged(&project.mixer, &asked)
        .into_iter()
        .filter_map(shown)
        .collect()
}
