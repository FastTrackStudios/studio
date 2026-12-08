//! The `drum-trigger` contract's parameters are the plug-in's (FTS
//! Trigger's tree, `ui/params.rs`): each id in the same place, with the same
//! name, ends, default, curve between and number of steps, and each choice
//! naming its positions as the plug-in prints them.

#![cfg(feature = "trigger-native")]

use drum_trigger_view::ui::params::TriggerParams;
use nice_plug::prelude::Params;
use parameters::{Normalized, ParameterId, Unit};

#[test]
fn every_contract_parameter_is_the_plugins_own_in_its_place() {
    let params = TriggerParams::default();
    let map = params.param_map();
    let mut wrong: Vec<String> = Vec::new();
    assert_eq!(
        map.len(),
        drum_trigger::PARAMETER_COUNT,
        "the plug-in has a parameter the contract doesn't"
    );
    for (place, described) in drum_trigger::parameters().into_iter().enumerate() {
        let ParameterId::Name(id) = &described.id else {
            panic!("named ids only")
        };
        let Some((at, ptr, _)) = map.get(place) else { continue };
        if at != id {
            wrong.push(format!("{place}: the plug-in has {at}, the contract {id}"));
            continue;
        }
        // SAFETY: `params` outlives `map` and every pointer in it.
        let (name, default, low, high, steps) = unsafe {
            (
                ptr.name().to_string(),
                ptr.default_plain_value(),
                ptr.preview_plain(0.0),
                ptr.preview_plain(1.0),
                ptr.step_count(),
            )
        };
        let close = |a: f64, b: f32| (a - f64::from(b)).abs() <= 1e-3 * a.abs().max(1.0);
        if name != described.name {
            wrong.push(format!("{id}: named {name:?}, the contract says {:?}", described.name));
        }
        if !close(described.default, default) || !close(described.min, low) || !close(described.max, high) {
            wrong.push(format!(
                "{id}: {low}..{high} from {default}, the contract says {}..{} from {}",
                described.min, described.max, described.default
            ));
        }
        if steps.map(|s| s as u32 + 1) != described.step_count() {
            wrong.push(format!("{id}: {steps:?} steps, the contract says {:?}", described.step_count()));
        }
        match (&described.unit, steps) {
            (Unit::Choice(names), Some(steps)) => {
                for (k, contract) in names.iter().enumerate() {
                    let theirs = unsafe { ptr.normalized_value_to_string(k as f32 / steps as f32, false) };
                    if theirs != *contract {
                        wrong.push(format!(
                            "{id}: position {k} is {theirs:?} in the plug-in, {contract:?} in the contract"
                        ));
                    }
                }
            }
            (_, None) => {
                for n in [0.1_f32, 0.25, 0.5, 0.8] {
                    let plain = unsafe { ptr.preview_plain(n) };
                    if !close(described.plain(Normalized::new(f64::from(n))), plain) {
                        wrong.push(format!("{id}: at {n} the plug-in has {plain}"));
                        break;
                    }
                }
            }
            (_, Some(_)) => {}
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
