//! Our own effects' settings: described, listed as their windows show them,
//! and set by name (`effect_settings`). All from the one list each effect's
//! contract keeps (`effects::settings_of`).

use effect_settings::{EffectSettingsAction, SettingRefused};
use parameters::{Parameter, ParameterId};
use plugin_host::{EffectDescription, ParameterListing, PluginError};
use project::ProjectAction;
use signal::Block;

use crate::effects::{self, BuiltInsRef};
use crate::{Engine, WorkedOut};

/// The kinds of effect with settings, as `effects.add_block` calls them.
pub(super) fn kinds(built_ins: &BuiltInsRef) -> Vec<String> {
    let mut kinds: Vec<&str> = effects::built_ins(built_ins);
    kinds.extend(built_ins.chain_names());
    kinds.sort_unstable();
    kinds.dedup();
    kinds
        .into_iter()
        .filter(|kind| settings(built_ins, kind).is_some_and(|all| !all.is_empty()))
        .map(|kind| format!("fts:{kind}"))
        .collect()
}

/// The settings of an effect called `kind`, nothing set.
fn settings(built_ins: &BuiltInsRef, kind: &str) -> Option<Vec<effects::Held>> {
    effects::settings_of(&Block::signal("1", kind), built_ins)
}

/// The effect called `effect` (`eq`, `fts:eq`) described.
///
/// # Errors
/// None of ours is called that.
pub(super) fn described(built_ins: &BuiltInsRef, effect: &str, filter: Option<&str>) -> Result<EffectDescription, PluginError> {
    let kind = effect.strip_prefix("fts:").unwrap_or(effect);
    let all = settings(built_ins, kind).ok_or_else(|| PluginError::NoSuchPlugin {
        id: format!("{effect} of our own: plugin_query.list_effect_kinds lists them"),
    })?;
    let all: Vec<Parameter> = all.into_iter().map(|(parameter, _)| parameter).collect();
    Ok(EffectDescription::of(format!("fts:{kind}"), &all, filter))
}

/// `block`'s settings and what each is at. Of a whole chain run as one
/// effect, the values its slot holds, by number.
pub(super) fn listed(block: &Block, built_ins: &BuiltInsRef, choices: bool) -> Vec<ParameterListing> {
    if let Some(all) = effects::settings_of(block, built_ins) {
        let one = |(at, (parameter, held)): (usize, &effects::Held)| {
            let text = parameter.text(*held);
            ParameterListing::of(at as u32, parameter, parameter.normalize(*held), text, choices)
        };
        return all.iter().enumerate().map(one).collect();
    }
    let numbered = block
        .params
        .iter()
        .filter_map(|(key, value)| Some((project_graph::effects::numbered(key)?, *value)));
    numbered
        .map(|(index, value)| {
            let bare = parameters::Unit::Number { decimals: 3 };
            let number = ParameterId::Number(index);
            let parameter = Parameter::new(number, format!("Parameter {index}"), bare, 0.0, 1.0, 0.0);
            ParameterListing::of(index, &parameter, parameters::Normalized::new(value), format!("{value:.3}"), false)
        })
        .collect()
}

/// The effect called what its block is, or by its processor.
fn called(block: &Block) -> String {
    if block.name.is_empty() {
        block.kind.processor().to_string()
    } else {
        block.name.clone()
    }
}

/// Each key `actions` leave doing nothing, as whoever asked for them is told.
pub(super) fn keys_left(project: &project::ProjectState, actions: &[ProjectAction]) -> Option<serde_json::Value> {
    let caused = effect_keying::caused(project, actions);
    let said = |fault: &effect_keying::KeyFault| {
        let (owner, _, block) = project.effects.block(fault.slot)?;
        Some(serde_json::json!({ "slot": fault.slot, "owner": owner, "effect": called(block), "why": fault.to_string() }))
    };
    let said: Vec<_> = caused.iter().filter_map(said).collect();
    (!said.is_empty()).then(|| said.into())
}

/// What keying the effect in `slot` from a track, or letting it go, comes to:
/// its one step, answered with what feeds and hears the key then.
///
/// # Errors
/// What `effect_keying` or the routing refuses.
fn keyed(project: &project::ProjectState, slot: u64, actions: Vec<ProjectAction>) -> Result<WorkedOut, actions::Refusal> {
    let now = project.apply_all(&actions).map_err(actions::Refusal::from)?;
    let (owner, _, block) = now.effects.block(slot).ok_or(SettingRefused::NoSuchEffect { slot })?;
    let fed: Vec<_> = effect_keying::fed_by(&now, slot)
        .into_iter()
        .filter_map(|send| now.routing.send(send))
        .map(|send| {
            let channels = match send.to {
                routing::Destination::Track { channels, .. } => format!("{}-{}", channels.start + 1, channels.start + channels.count),
                routing::Destination::Hardware { .. } => String::new(),
            };
            let name = now.tracks.get(send.from).map(|track| track.name.clone());
            serde_json::json!({ "send": send.id, "track": send.from, "name": name, "channels": channels })
        })
        .collect();
    let listening: Vec<String> = block
        .key_switches()
        .into_iter()
        .filter(|switch| switch.is_on(block))
        .map(|switch| switch.name)
        .collect();
    let problem = effect_keying::faults(&now, owner).into_iter().find(|fault| fault.slot == slot);
    let mut answer = serde_json::json!({
        "slot": slot,
        "effect": called(block),
        "changed": !actions.is_empty(),
        "fed_by": fed,
        "listening": listening,
    });
    if let Some(problem) = problem {
        answer["problem"] = problem.to_string().into();
    }
    Ok(WorkedOut { actions, answer })
}

impl Engine {
    /// What `asked` comes to for `project`: one step, answered with what each
    /// setting was and is, or what feeds and hears the key.
    ///
    /// # Errors
    /// No such effect, a setting it hasn't or doesn't take, or a key it can't
    /// be given.
    pub(super) fn settings_set(
        &self,
        project: &project::ProjectState,
        asked: &EffectSettingsAction,
    ) -> Result<WorkedOut, actions::Refusal> {
        let (slot, settings) = match asked {
            EffectSettingsAction::SetEffectSettings { slot, settings } => (slot, settings),
            EffectSettingsAction::KeyFrom { slot, from, band } => {
                return keyed(
                    project,
                    *slot,
                    effect_keying::key_from(project, *slot, track::TrackId(*from), *band)?,
                );
            }
            EffectSettingsAction::ReleaseKey { slot, band } => return keyed(project, *slot, effect_keying::let_go(project, *slot, *band)?),
        };
        let (owner, layer, block) = project.effects.block(*slot).ok_or(SettingRefused::NoSuchEffect { slot: *slot })?;
        let effect = called(block);
        let all = effects::settings_of(block, &self.built_ins()).ok_or_else(|| SettingRefused::NotOurs { effect: effect.clone() })?;
        let (list, held): (Vec<Parameter>, Vec<f64>) = all.into_iter().unzip();
        let settled = effect_settings::settle(&effect, &list, settings)?;
        let mut changes: Vec<(String, f64)> = Vec::new();
        let mut set = Vec::new();
        for one in &settled {
            let (parameter, was) = (&list[one.at], held[one.at]);
            let id = signal::parameter_key(&parameter.id);
            set.push(serde_json::json!({
                "id": id,
                "name": parameter.name,
                "was": parameter.text(was),
                "now": parameter.text(one.held),
                "held": one.held,
            }));
            if was != one.held {
                changes.push((id, one.held));
            }
        }
        let edit = signal::ChainAction::EditBlock {
            layer: layer.to_string(),
            block: block.id.clone(),
            changes: changes.clone(),
            editor: None,
        };
        let step = ProjectAction::Effects(effect_chains::EffectsAction { owner, action: edit });
        let actions = if changes.is_empty() { Vec::new() } else { vec![step] };
        let mut answer = serde_json::json!({ "slot": slot, "effect": effect, "set": set });
        if let Some(keys) = keys_left(project, &actions) {
            answer["keys"] = keys;
        }
        Ok(WorkedOut { actions, answer })
    }
}
