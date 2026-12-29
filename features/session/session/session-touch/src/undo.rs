//! What a thumb's edits are undone by, where the host has no history of its
//! own (a browser): each edit these pages make has an inverse, and a drag is
//! one step however many edits it made.

use comping::{Choice, CompingAction};
use marker::MarkerAction;
use mixer::{MixerAction, StripId};
use project::lanes::LaneAction;
use project::{ProjectAction, ProjectState};
use routing::RoutingAction;

/// What takes `action`, about to be made on `project`, back; none for one
/// these pages don't make.
pub fn inverse(project: &ProjectState, action: &ProjectAction) -> Option<ProjectAction> {
    let strip = |id: StripId| match id {
        StripId::Track(track) => project.mixer.strip(track),
        StripId::Master(_) => project.mixer.master,
    };
    Some(match action {
        ProjectAction::Mixer(action) => match *action {
            MixerAction::SetVolume { id, .. } => MixerAction::SetVolume { id, gain: strip(id).gain },
            MixerAction::SetMute { id, .. } => MixerAction::SetMute {
                id,
                muted: strip(id).muted,
            },
            MixerAction::SetSolo { id, .. } => MixerAction::SetSolo {
                id,
                soloed: project.mixer.strip(id).soloed,
            },
            MixerAction::SetRecordArm { id, .. } => MixerAction::SetRecordArm {
                id,
                armed: project.mixer.strip(id).armed,
            },
            _ => return None,
        }
        .into(),
        ProjectAction::Routing(action) => match action {
            RoutingAction::AddSend { send } => RoutingAction::RemoveSend { id: send.id },
            RoutingAction::SetSendLevel { id, .. } => RoutingAction::SetSendLevel {
                id: *id,
                gain: project.routing.send(*id)?.gain,
            },
            RoutingAction::SetSendMute { id, .. } => RoutingAction::SetSendMute {
                id: *id,
                muted: project.routing.send(*id)?.muted,
            },
            _ => return None,
        }
        .into(),
        ProjectAction::Marker(action) => {
            let mark = |id| project.marks.markers().iter().find(|mark| mark.id == id).cloned();
            match action {
                MarkerAction::AddMarker { marker } => MarkerAction::RemoveMarker { id: marker.id },
                MarkerAction::RemoveMarker { id } => MarkerAction::AddMarker { marker: mark(*id)? },
                MarkerAction::RenameMarker { id, .. } => MarkerAction::RenameMarker {
                    id: *id,
                    name: mark(*id)?.name,
                },
                _ => return None,
            }
            .into()
        }
        ProjectAction::Lanes(LaneAction {
            owner,
            action: CompingAction::PlayLane { .. },
        }) => {
            let action = match project.compings.get(*owner)?.active() {
                Some(Choice::Lane(lane)) => CompingAction::PlayLane { lane },
                Some(Choice::Comp(id)) => CompingAction::SetActiveComp { id: Some(id) },
                None => CompingAction::SetActiveComp { id: None },
            };
            ProjectAction::Lanes(LaneAction { owner: *owner, action })
        }
        _ => return None,
    })
}

/// One step: what takes it back, in order, and what makes it again.
#[derive(Debug, Clone, PartialEq, Default)]
struct Step {
    back: Vec<ProjectAction>,
    again: Vec<ProjectAction>,
}

/// The steps made here, and those undone.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct History {
    done: Vec<Step>,
    undone: Vec<Step>,
    /// A drag is on: whether it has made its step yet.
    held: Option<bool>,
}

impl History {
    /// A drag begins or ends.
    pub fn hold(&mut self, on: bool) {
        self.held = on.then_some(false);
    }

    /// `action` made on `before`.
    pub fn did(&mut self, before: &ProjectState, action: &ProjectAction) {
        let Some(back) = inverse(before, action) else { return };
        self.undone.clear();
        if self.held == Some(true)
            && let Some(step) = self.done.last_mut()
        {
            // The same thing moved further: only where it ends matters.
            if step.again.last().is_some_and(|last| same_thing(last, action)) {
                step.again.pop();
            } else {
                step.back.insert(0, back);
            }
            step.again.push(action.clone());
            return;
        }
        self.done.push(Step {
            back: vec![back],
            again: vec![action.clone()],
        });
        if self.held.is_some() {
            self.held = Some(true);
        }
    }

    /// What undoes the last step (`back`), or makes the last undone again;
    /// nothing when there's none.
    pub fn step(&mut self, back: bool) -> Vec<ProjectAction> {
        let (from, to) = if back {
            (&mut self.done, &mut self.undone)
        } else {
            (&mut self.undone, &mut self.done)
        };
        let Some(step) = from.pop() else { return Vec::new() };
        let actions = if back { step.back.clone() } else { step.again.clone() };
        to.push(step);
        actions
    }
}

/// Two levels of one strip or send.
fn same_thing(a: &ProjectAction, b: &ProjectAction) -> bool {
    match (a, b) {
        (ProjectAction::Mixer(MixerAction::SetVolume { id: a, .. }), ProjectAction::Mixer(MixerAction::SetVolume { id: b, .. })) => a == b,
        (
            ProjectAction::Routing(RoutingAction::SetSendLevel { id: a, .. }),
            ProjectAction::Routing(RoutingAction::SetSendLevel { id: b, .. }),
        ) => a == b,
        _ => false,
    }
}
