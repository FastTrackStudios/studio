//! The `eq` contract's parameters are the plug-in's: for every stage, each
//! id is in the plug-in's tree with the same name, the same ends, the same
//! default and the same curve between, and the same number of steps. The
//! contract was written from `plugin-core`'s `fx/eq.rs`; this keeps the two
//! from drifting apart until that tree is built from the contract.
//!
//! Two kinds of difference are the contract's on purpose, and named here:
//! the plug-in's on/off switches are 0 to 1 floats with no steps, the
//! contract's toggles (or two-way choices); and band 2's default shape (see
//! `eq::band_default`).

#![cfg(feature = "eq-native")]

use nice_plug::prelude::Params;
use parameters::{Normalized, ParameterId};

#[test]
fn every_contract_parameter_is_the_plugins_own_in_every_stage() {
    let params = plugin_core::fx::eq::FtsEqParams::default();
    let map = params.param_map();
    let mut wrong: Vec<String> = Vec::new();
    let band_2_shape = eq::band_id(eq::id::BAND_SHAPE, 1);
    for stage in 0..eq::MAX_STAGES {
        for described in eq::parameters() {
            let ParameterId::Name(bare) = &described.id else {
                panic!("named ids only")
            };
            let id = eq::stage_id(stage, bare);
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
            let default_differs = !close(described.default, default);
            if *bare == band_2_shape {
                // The one default the contract differs on: the plug-in's 3 (a Low Cut).
                assert!(default_differs && default == 3.0 && described.default == 2.0, "{id}: {default}");
            } else if default_differs || !close(described.min, low) || !close(described.max, high) {
                wrong.push(format!(
                    "{id}: {low}..{high} from {default}, the contract says {}..{} from {}",
                    described.min, described.max, described.default
                ));
            }
            let switch = steps.is_none() && low == 0.0 && high == 1.0 && described.step_count() == Some(2);
            if !switch && steps.map(|s| s as u32 + 1) != described.step_count() {
                wrong.push(format!("{id}: {steps:?} steps, the contract says {:?}", described.step_count()));
            }
            // A stepped one (a choice, a switch) is its ends and its steps.
            let curve = if described.step_count().is_some() {
                &[][..]
            } else {
                &[0.1_f32, 0.25, 0.5, 0.8][..]
            };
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

#[test]
fn the_plugins_models_are_the_contracts() {
    for (index, model) in eq::MODELS.iter().enumerate() {
        assert_eq!(plugin_core::fx::eq::model_id(index as i32), model.id);
        assert_eq!(plugin_core::fx::eq::model_name(index as i32), model.name);
        assert_eq!(plugin_core::fx::eq::model_for_id(model.id), Some(index as i32));
    }
    assert_eq!(plugin_core::fx::eq::NUM_BANDS, eq::BANDS);
    assert_eq!(plugin_core::fx::eq::MAX_STAGES, eq::MAX_STAGES);
}
