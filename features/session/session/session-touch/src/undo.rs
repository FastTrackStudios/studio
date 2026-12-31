//! What a thumb's edits are undone by, where the host has no history of its
//! own (a browser): each edit these pages make has an inverse, and a drag is
//! one step however many edits it made.

use std::collections::BTreeSet;

use comping::{Choice, CompingAction};
use effect_chains::{EffectsAction, Owner};
use marker::MarkerAction;
use mixer::{MixerAction, StripId};
use project::lanes::LaneAction;
use project::{ProjectAction, ProjectState};
use routing::RoutingAction;
use signal::{Block, ChainAction};

/// What takes `action`, about to be made on `project`, back, in order;
/// nothing for one these pages don't make.
pub fn inverse(project: &ProjectState, action: &ProjectAction) -> Vec<ProjectAction> {
    if matches!(action, ProjectAction::Mixer(MixerAction::ClearSolo)) {
        return project
            .mixer
            .strips()
            .filter(|(_, strip)| strip.soloed)
            .map(|(id, _)| MixerAction::SetSolo { id, soloed: true }.into())
            .collect();
    }
    if let ProjectAction::Effects(EffectsAction { owner, action }) = action {
        let back = of_an_effect(project, *owner, action).unwrap_or_default();
        let whole = |action| ProjectAction::Effects(EffectsAction { owner: *owner, action });
        return back.into_iter().map(whole).collect();
    }
    of_one(project, action).into_iter().collect()
}

/// [`inverse`] of an edit to a block of `owner`'s effects.
fn of_an_effect(project: &ProjectState, owner: Owner, action: &ChainAction) -> Option<Vec<ChainAction>> {
    let held = |layer: &str, block: &str| {
        let lanes = &project.effects.chain(owner)?.lanes;
        lanes.iter().find(|each| each.name == layer)?.block(block)
    };
    let chain = project.effects.chain(owner);
    let knob = |name: &str| chain?.macros.iter().find(|knob| knob.name == name);
    Some(match action {
        ChainAction::AddBlock { layer, block, .. } => vec![ChainAction::RemoveBlock {
            layer: layer.clone(),
            block: block.id.clone(),
        }],
        ChainAction::SetMacro { name, .. } => vec![ChainAction::SetMacro {
            name: name.clone(),
            value: knob(name)?.value,
        }],
        ChainAction::PutMacro { knob: put, .. } => vec![match knob(&put.name) {
            Some(was) => ChainAction::PutMacro {
                knob: was.clone(),
                at: None,
            },
            None => ChainAction::RemoveMacro { name: put.name.clone() },
        }],
        ChainAction::SetBlockParameter {
            layer, block, parameter, ..
        }
        | ChainAction::ResetBlockParameter { layer, block, parameter } => {
            put_back(held(layer, block)?, (layer.as_str(), block.as_str()), std::iter::once(parameter))
        }
        // What an editor of its own kept isn't these pages'.
        ChainAction::EditBlock {
            layer,
            block,
            changes,
            editor: None,
        } => put_back(
            held(layer, block)?,
            (layer.as_str(), block.as_str()),
            changes.iter().map(|(parameter, _)| parameter),
        ),
        ChainAction::BypassBlock { layer, block, .. } => vec![ChainAction::BypassBlock {
            layer: layer.clone(),
            block: block.clone(),
            bypass: held(layer, block)?.bypass,
        }],
        ChainAction::SetBlockText { layer, block, key, .. } => vec![ChainAction::SetBlockText {
            layer: layer.clone(),
            block: block.clone(),
            key: key.clone(),
            text: held(layer, block)?.texts.get(key).cloned(),
        }],
        ChainAction::SetBlockFace { layer, block, .. } => vec![ChainAction::SetBlockFace {
            layer: layer.clone(),
            block: block.clone(),
            face: held(layer, block)?.face.clone(),
        }],
        ChainAction::SetBlockAsset { layer, block, .. } => vec![ChainAction::SetBlockAsset {
            layer: layer.clone(),
            block: block.clone(),
            asset: held(layer, block)?.asset.clone(),
        }],
        // Another state lets go of every value set over the one before.
        ChainAction::SetBlockState { layer, block, .. } => {
            let was = held(layer, block)?;
            let state = ChainAction::SetBlockState {
                layer: layer.clone(),
                block: block.clone(),
                state: was.state.clone(),
            };
            let values = put_back(was, (layer.as_str(), block.as_str()), was.params.keys());
            std::iter::once(state).chain(values).collect()
        }
        _ => return None,
    })
}

/// `parameters` as they are in `block` now: the ones set at their values, the
/// others let go of.
fn put_back<'a>(block: &Block, (layer, id): (&str, &str), parameters: impl Iterator<Item = &'a String>) -> Vec<ChainAction> {
    let parameters: BTreeSet<&String> = parameters.collect();
    let (set, unset): (Vec<&String>, Vec<&String>) = parameters.into_iter().partition(|name| block.params.contains_key(*name));
    let changes: Vec<(String, f64)> = set.into_iter().map(|name| (name.clone(), block.params[name])).collect();
    let values = (!changes.is_empty()).then(|| ChainAction::EditBlock {
        layer: layer.to_owned(),
        block: id.to_owned(),
        changes,
        editor: None,
    });
    let let_go = unset.into_iter().map(|parameter| ChainAction::ResetBlockParameter {
        layer: layer.to_owned(),
        block: id.to_owned(),
        parameter: parameter.clone(),
    });
    values.into_iter().chain(let_go).collect()
}

/// [`inverse`] of what isn't an effect's.
fn of_one(project: &ProjectState, action: &ProjectAction) -> Option<ProjectAction> {
    let strip = |id: StripId| match id {
        StripId::Track(track) => project.mixer.strip(track),
        StripId::Master(_) => project.mixer.master,
    };
    Some(match action {
        ProjectAction::Mixer(action) => match *action {
            MixerAction::SetVolumeLocked { id, .. } => MixerAction::SetVolumeLocked {
                id,
                locked: strip(id).volume_locked,
                level: strip(id).locked_level,
            },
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
    /// Labels in the same order as the sheet's Undo and Redo.
    pub fn labels(&self) -> [Option<String>; 2] {
        [&self.done, &self.undone].map(|steps| {
            let step = steps.last()?;
            Some(
                step.again
                    .iter()
                    .find_map(|action| match action.undo() {
                        project::Undo::Step(name) => Some(name),
                        _ => None,
                    })
                    .unwrap_or("Edit")
                    .to_owned(),
            )
        })
    }

    /// A drag begins or ends.
    pub fn hold(&mut self, on: bool) {
        self.held = on.then_some(false);
    }

    /// `action` made on `before`.
    pub fn did(&mut self, before: &ProjectState, action: &ProjectAction) {
        let back = inverse(before, action);
        if back.is_empty() {
            return;
        }
        self.undone.clear();
        if self.held == Some(true)
            && let Some(step) = self.done.last_mut()
        {
            // The same thing moved further: only where it ends matters.
            if let Some(n) = step.again.iter().position(|made| same_thing(made, action)) {
                step.again.remove(n);
            } else {
                step.back.splice(0..0, back);
            }
            step.again.push(action.clone());
            return;
        }
        self.done.push(Step {
            back,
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
                ChainAction::SetBlockParameter { block, parameter, .. } => Some((action.owner, block.clone(), vec![parameter.clone()])),
                ChainAction::SetMacro { name, .. } => Some((action.owner, String::new(), vec![name.clone()])),
                ChainAction::EditBlock {
                    block,
                    changes,
                    editor: None,
                    ..
                } => Some((action.owner, block.clone(), changes.iter().map(|(name, _)| name.clone()).collect())),
                _ => None,
            };
            of(a).is_some() && of(a) == of(b)
        }
        _ => false,
    }
}
