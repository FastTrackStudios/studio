//! The `comp` and `limiter` contracts' parameters are the plug-ins': each
//! id is in the plug-in's tree (the compressor's in every stage) with the
//! same name, the same ends, the same default, the same curve between and
//! the same number of steps. The contracts were written from
//! `plugin-core`'s `fx/comp.rs` and `fx/limiter.rs`; this keeps the two
//! from drifting apart until those trees are built from the contracts.

#![cfg(feature = "comp-native")]

use nice_plug::prelude::{ParamPtr, Params};
use parameters::{Normalized, Parameter, ParameterId};

/// What's wrong with `described` against the plug-in's `ptr` under `id`.
fn differences(id: &str, described: &Parameter, ptr: ParamPtr) -> Vec<String> {
    let mut wrong = Vec::new();
    // SAFETY: the caller's params outlive the map `ptr` came from.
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
    // A stepped one (a choice, a switch) is its ends and its steps; nice-plug
    // previews a switch's position as itself.
    let curve = if steps.is_some() { &[][..] } else { &[0.1_f32, 0.25, 0.5, 0.8][..] };
    for &n in curve {
        // SAFETY: as above.
        let plain = unsafe { ptr.preview_plain(n) };
        let theirs = described.plain(Normalized::new(f64::from(n)));
        if !close(theirs, plain) {
            wrong.push(format!("{id}: at {n} the plug-in has {plain}, the contract {theirs}"));
            break;
        }
    }
    wrong
}

#[test]
fn every_compressor_parameter_is_the_plugins_own_in_every_stage() {
    let params = plugin_core::fx::comp::CompParams::default();
    let map = params.param_map();
    let mut wrong: Vec<String> = Vec::new();
    for stage in 0..comp::MAX_STAGES {
        for described in comp::parameters() {
            let ParameterId::Name(bare) = &described.id else {
                panic!("named ids only")
            };
            let id = comp::stage_id(stage, bare);
            match map.iter().find(|(at, _, _)| *at == id) {
                Some((_, ptr, _)) => wrong.extend(differences(&id, &described, *ptr)),
                None => wrong.push(format!("{id}: not in the plug-in")),
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_limiter_parameter_is_the_plugins_own() {
    let params = plugin_core::fx::limiter::LimiterParams::default();
    let map = params.param_map();
    let mut wrong: Vec<String> = Vec::new();
    for described in limiter::parameters() {
        let ParameterId::Name(id) = &described.id else {
            panic!("named ids only")
        };
        match map.iter().find(|(at, _, _)| at == id) {
            Some((_, ptr, _)) => wrong.extend(differences(id, &described, *ptr)),
            None => wrong.push(format!("{id}: not in the plug-in")),
        }
    }
    // And nothing of the plug-in's is missing from the contract.
    for (id, _, _) in &map {
        if limiter::position(id).is_none() {
            wrong.push(format!("{id}: not in the contract"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_profile_choice_is_labelled_as_the_plugin_labels_it() {
    let labels: Vec<&str> = comp::profiles::PROFILES.iter().map(|p| p.label).collect();
    assert_eq!(labels, plugin_core::fx::comp::PROFILE_LABELS);
    assert_eq!(comp::STYLE_LABELS, plugin_core::fx::comp::STYLE_LABELS);
    assert_eq!(comp::CHARACTER_LABELS, plugin_core::fx::comp::CHARACTER_LABELS);
    assert_eq!(comp::SC_SHAPE_LABELS, plugin_core::fx::comp::SC_SHAPE_LABELS);
    let freqs: Vec<f64> = plugin_core::fx::comp::SC_DEFAULT_FREQS.iter().map(|f| f64::from(*f)).collect();
    assert_eq!(freqs, comp::SC_DEFAULT_FREQS);
    assert_eq!(comp::MIN_ATTACK_MS, plugin_core::fx::comp::MIN_ATTACK_MS);
    assert_eq!(comp::MAX_RELEASE_MS, plugin_core::fx::comp::MAX_RELEASE_MS);
    assert_eq!(
        comp::ATTACK_DEFAULT_NOTE as usize,
        plugin_core::fx::comp::ATTACK_DEFAULT_DIV.index()
    );
    assert_eq!(
        comp::RELEASE_DEFAULT_NOTE as usize,
        plugin_core::fx::comp::RELEASE_DEFAULT_DIV.index()
    );
}
