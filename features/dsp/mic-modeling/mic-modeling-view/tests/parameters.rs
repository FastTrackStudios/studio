//! The `mic-modeling` contract's parameters are the plug-in's: each id is
//! in the plug-in's tree in the same place, with the same name, the same
//! ends, the same default and the same curve between, and the same number
//! of steps. A percent is the one difference, of unit only: the plug-in's
//! run to 100, the contract's are fractions, so they're compared times 100.

#![cfg(feature = "mic-ui")]

use nice_plug::prelude::Params;
use parameters::{Normalized, ParameterId, Unit};

#[test]
fn every_contract_parameter_is_the_plugins_own_in_its_place() {
    let params = plugin_core::fx::mic::MicParams::default();
    let map = params.param_map();
    let mut wrong: Vec<String> = Vec::new();
    assert_eq!(
        map.len(),
        mic_modeling::PARAMETER_COUNT,
        "the plug-in has a parameter the contract doesn't"
    );
    for (place, described) in mic_modeling::parameters().into_iter().enumerate() {
        let ParameterId::Name(id) = &described.id else {
            panic!("named ids only")
        };
        let Some((at, ptr, _)) = map.get(place) else { continue };
        if at != id {
            wrong.push(format!("{place}: the plug-in has {at}, the contract {id}"));
            continue;
        }
        let scale = if matches!(described.unit, Unit::Percent) { 100.0 } else { 1.0 };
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
        let close = |a: f64, b: f32| (a * scale - f64::from(b)).abs() <= 1e-3 * (a * scale).abs().max(1.0);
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
        if steps.is_none() {
            for n in [0.1_f32, 0.25, 0.5, 0.8] {
                let plain = unsafe { ptr.preview_plain(n) };
                if !close(described.plain(Normalized::new(f64::from(n))), plain) {
                    wrong.push(format!("{id}: at {n} the plug-in has {plain}"));
                    break;
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
