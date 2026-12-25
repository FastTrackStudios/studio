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
use crate::rides::{self, Ride};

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

/// One strip a held control moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moved {
    pub id: StripId,
    /// What it shows.
    pub seen: f64,
    /// Its own value there: none where only its envelope can say it.
    pub own: Option<f64>,
    /// What's written to its envelope, on one being written.
    pub told: f64,
}

/// [`held`] while `rides` play: `drag` on strip `id` held where it shows
/// `seen`.
#[must_use]
pub fn held_riding(project: &ProjectState, rides: &[Ride], id: StripId, drag: Drag, seen: f64, alone: bool) -> Vec<Moved> {
    let level = |id: StripId| match id {
        StripId::Track(track) => project.mixer.strip(track).gain,
        StripId::Master(_) => project.mixer.master.gain,
    };
    let moved = |id: StripId, seen: f64, own: Option<f64>| Moved {
        id,
        seen,
        own,
        told: rides::told(rides, id, drag, seen, level(id)),
    };
    let Some(own) = rides::own(rides, id, drag, seen) else {
        return vec![moved(id, seen, None)];
    };
    let all = held(project, id, drag, own, alone).into_iter();
    all.map(|(id, own)| {
        let kept = rides::own(rides, id, drag, own).map(|_| own);
        moved(id, rides::shown(rides, id, drag, own), kept)
    })
    .collect()
}

/// What a control let go of writes to the strips themselves, of those it
/// `moved`: none on one whose envelope was `written`.
#[must_use]
pub fn let_go(project: &ProjectState, moved: &[Moved], drag: Drag, written: &[StripId], alone: bool) -> Option<Edit> {
    let first = moved.first()?;
    if written.is_empty() {
        return Some(edit(project, crate::gesture::set(drag, first.id, first.own?)?, alone));
    }
    // Some of the group are written, some are not: each of these its own.
    let own = moved.iter().filter(|moved| !written.contains(&moved.id));
    let actions: Vec<ProjectAction> = own
        .filter_map(|moved| match crate::gesture::set(drag, moved.id, moved.own?)? {
            Edit::Project(action) => Some(action),
            _ => None,
        })
        .collect();
    (!actions.is_empty()).then_some(Edit::Together(actions))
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
