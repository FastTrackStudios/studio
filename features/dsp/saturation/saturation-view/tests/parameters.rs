//! The `saturation` contract's parameters are the plug-in's: for every stage,
//! each id is in the plug-in's tree with the same name, the same ends, the
//! same default and the same curve between, and the same number of steps.
//! The contract was written from `plugin-core`'s `fx/saturate.rs`; this keeps
//! the two from drifting apart until that tree is built from the contract.

#![cfg(feature = "saturate-native")]

use nice_plug::prelude::Params;
use parameters::{Normalized, ParameterId};

#[test]
fn every_contract_parameter_is_the_plugins_own_in_every_stage() {
    let params = plugin_core::fx::saturate::SatParams::default();
    let map = params.param_map();
    let mut wrong: Vec<String> = Vec::new();
    for stage in 0..saturation::MAX_STAGES {
        for described in saturation::parameters() {
            let ParameterId::Name(bare) = &described.id else {
                panic!("named ids only")
            };
            let id = saturation::stage_id(stage, bare);
            let Some((_, ptr, _)) = map.iter().find(|(at, _, _)| *at == id) else {
                wrong.push(format!("{id}: not in the plug-in"));
                continue;
            };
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
            // A stepped one (a choice, a switch) is its ends and its steps;
            // nice-plug previews a switch's position as itself.
            let curve = if steps.is_some() { &[][..] } else { &[0.1_f32, 0.25, 0.5, 0.8][..] };
            for &n in curve {
                let plain = unsafe { ptr.preview_plain(n) };
                let theirs = described.plain(Normalized::new(f64::from(n)));
                if !close(theirs, plain) {
                    wrong.push(format!("{id}: at {n} the plug-in has {plain}, the contract {theirs}"));
                    break;
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
