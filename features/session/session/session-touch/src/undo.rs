//! What a thumb's edits are undone by, where the host has no history of its
//! own (a browser): each edit these pages make has an inverse, and a drag is
//! one step however many edits it made.

use comping::{Choice, CompingAction};
use effect_chains::EffectsAction;
use marker::MarkerAction;
use mixer::{MixerAction, StripId};
use project::lanes::LaneAction;
use project::{ProjectAction, ProjectState};
use routing::RoutingAction;
use signal::ChainAction;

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
            MixerAction::SetPan { id, .. } => MixerAction::SetPan { id, pan: strip(id).pan },
            _ => return None,
        }
        .into(),
        ProjectAction::Effects(EffectsAction { owner, action }) => {
            let held = |layer: &str, block: &str| {
                let lanes = &project.effects.chain(*owner)?.lanes;
                lanes.iter().find(|each| each.name == layer)?.block(block)
            };
            let chain = project.effects.chain(*owner);
            let knob = |name: &str| chain?.macros.iter().find(|knob| knob.name == name);
            let action = match action {
                ChainAction::SetBlockParameter {
                    layer, block, parameter, ..
                } => match held(layer, block)?.params.get(parameter) {
                    Some(value) => ChainAction::SetBlockParameter {
                        layer: layer.clone(),
                        block: block.clone(),
                        parameter: parameter.clone(),
                        value: *value,
                    },
                    None => ChainAction::ResetBlockParameter {
                        layer: layer.clone(),
                        block: block.clone(),
                        parameter: parameter.clone(),
                    },
                },
                ChainAction::ResetBlockParameter { layer, block, parameter } => ChainAction::SetBlockParameter {
                    layer: layer.clone(),
                    block: block.clone(),
                    parameter: parameter.clone(),
                    value: *held(layer, block)?.params.get(parameter)?,
                },
                ChainAction::BypassBlock { layer, block, .. } => ChainAction::BypassBlock {
                    layer: layer.clone(),
                    block: block.clone(),
                    bypass: held(layer, block)?.bypass,
                },
                ChainAction::AddBlock { layer, block, .. } => ChainAction::RemoveBlock {
                    layer: layer.clone(),
                    block: block.id.clone(),
                },
                ChainAction::SetMacro { name, .. } => ChainAction::SetMacro {
                    name: name.clone(),
                    value: knob(name)?.value,
                },
                ChainAction::PutMacro { knob: put, .. } => match knob(&put.name) {
                    Some(was) => ChainAction::PutMacro {
                        knob: was.clone(),
                        at: None,
                    },
                    None => ChainAction::RemoveMacro { name: put.name.clone() },
                },
                _ => return None,
            };
            ProjectAction::Effects(EffectsAction { owner: *owner, action })
        }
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
            if let Some(n) = step.again.iter().position(|made| same_thing(made, action)) {
                step.again.remove(n);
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

    /// A compound edit such as moving several items. The host derives the
    /// inverse from the two project states so overlaps and fades return too.
    pub fn together(&mut self, back: Vec<ProjectAction>, again: Vec<ProjectAction>) {
        if back.is_empty() || again.is_empty() {
            return;
        }
        self.undone.clear();
        self.done.push(Step { back, again });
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

/// Two values of one level, pan or control.
fn same_thing(a: &ProjectAction, b: &ProjectAction) -> bool {
    match (a, b) {
        (ProjectAction::Mixer(MixerAction::SetVolume { id: a, .. }), ProjectAction::Mixer(MixerAction::SetVolume { id: b, .. })) => a == b,
        (
            ProjectAction::Routing(RoutingAction::SetSendLevel { id: a, .. }),
            ProjectAction::Routing(RoutingAction::SetSendLevel { id: b, .. }),
        ) => a == b,
        (ProjectAction::Mixer(MixerAction::SetPan { id: a, .. }), ProjectAction::Mixer(MixerAction::SetPan { id: b, .. })) => a == b,
        (ProjectAction::Effects(a), ProjectAction::Effects(b)) => {
            let of = |action: &EffectsAction| match &action.action {
                ChainAction::SetBlockParameter { block, parameter, .. } => Some((action.owner, block.clone(), parameter.clone())),
                ChainAction::SetMacro { name, .. } => Some((action.owner, String::new(), name.clone())),
                _ => None,
            };
            of(a).is_some() && of(a) == of(b)
        }
        _ => false,
    }
}
