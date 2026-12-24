//! Saved states written by `signal-dsp` before its values moved here
//! (`tests/fixtures/*.json`, written by `SignalState::to_blob` at
//! `740348db8`) load, keep the chain's rule, and write back the same.

extern crate std;
#[allow(unused_imports)]
use std::{
    borrow::ToOwned,
    boxed::Box,
    eprintln, format, println,
    string::{String, ToString},
    vec,
    vec::Vec,
};

use crate::{BlockKind, Instance, Phase, SignalState};

fn load(name: &str) -> (serde_json::Value, SignalState) {
    let path = format!("{}/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).expect("the fixture is there");
    let value: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    let state: SignalState = serde_json::from_str(&text).expect("an old state loads");
    (value, state.check_version().expect("version 1"))
}

#[test]
fn every_old_state_loads_keeps_its_rule_and_writes_back_the_same() {
    for name in ["dsp-chain", "guitar-rig", "drum-kit-port", "every-field"] {
        let (value, state) = load(name);
        assert_eq!(state.chain.check(), Ok(()), "{name}");
        // As text, as `to_blob` writes it (a `Value` would widen each f32).
        let back: serde_json::Value = serde_json::from_slice(&serde_json::to_vec(&state).expect("writes")).expect("JSON");
        assert_eq!(back, value, "{name} writes back the same");
    }
}

#[test]
fn an_old_state_reads_as_the_chain_it_was() {
    let (_, state) = load("every-field");
    let main = &state.chain.lanes[0];
    let gate = main.block("rescue.gate").expect("the gate");
    assert_eq!(
        (gate.phase, gate.key.as_deref(), gate.params["threshold"]),
        (Some(Phase::Rescue), Some("Trig"), -32.0)
    );
    let verb = main.block("depth.verb").expect("the plug-in");
    assert_eq!(verb.kind.processor().to_string(), "clap:com.valhalla.supermassive");
    assert!(matches!(&verb.fallback.as_ref().expect("a fallback").kind, BlockKind::Signal(name) if name == "reverb"));
    assert_eq!(
        (verb.wet, verb.unloaded, verb.name.as_str(), verb.module.as_deref()),
        (1.0, false, "", None)
    );
    let level = main.block("polish.level").expect("the leveler");
    assert!(level.bypass && level.analysis.is_some());
    assert_eq!(state.chain.macros[0].targets.len(), 2);
    let (_, port) = load("drum-kit-port");
    assert!(matches!(port.instance, Instance::Port(ref link) if link.port.0 == "Drums/Kick/Sum/In"));
}
