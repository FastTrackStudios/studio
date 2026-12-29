use alloc::collections::BTreeMap;
use alloc::{format, vec};

use super::*;
use crate::state::{LaneSpec, MacroSpec, MacroTarget};

fn preset(block: BlockSpec, macros: Vec<MacroSpec>) -> Preset {
    Preset {
        name: "old".into(),
        inputs: 2,
        outputs: 2,
        lanes: vec![LaneSpec {
            name: "Main".into(),
            input: vec![0, 1],
            blocks: vec![block],
            ..LaneSpec::default()
        }],
        macros,
        bypass: false,
        macro_set: Default::default(),
    }
}

fn target(param: &str, mode: MacroMode, min: f32, max: f32) -> MacroTarget {
    MacroTarget {
        lane: "Main".into(),
        block: "b".into(),
        param: param.into(),
        mode,
        min,
        max,
        ..Default::default()
    }
}

fn macros(targets: Vec<MacroTarget>) -> Vec<MacroSpec> {
    serde_json::from_value::<Vec<MacroSpec>>(serde_json::json!([{ "name": "M", "targets": [] }]))
        .map(|mut m| {
            m[0].targets = targets;
            m
        })
        .expect("a macro")
}

fn params(block: &BlockSpec) -> BTreeMap<String, f64> {
    block.params.clone()
}

#[test]
fn an_old_eq_block_reads_as_the_contracts_ids() {
    let mut block = BlockSpec::signal("b", "eq");
    for (id, value) in [
        ("band.3.used", 1.0),
        ("band.3.freq", 250.0),
        ("band.3.q", 0.707),
        ("band.3.shape", 1.0),
        ("gain_scale", 0.5),
    ] {
        block.params.insert(id.into(), value);
    }
    let upgraded = upgrade(&preset(block, Vec::new()));
    let p = params(&upgraded.lanes[0].blocks[0]);
    assert!(
        p.keys().all(|k| !plugin_processors::eq::legacy::only_old(k)),
        "no old id left: {p:?}"
    );
    // What the old engine was given: 250 Hz through its knob's taper and
    // back (a block's value always went that way), 249.99997.
    let old = &plugin_processors::eq::legacy::targets()[2 * 7 + 3];
    assert_eq!(p["freq_3"], f64::from(old.modulated(250.0, 0.0)));
    assert!((p["freq_3"] - 250.0).abs() < 1e-4);
    assert_eq!(p["type_3"], 1.0);
    assert_eq!(p["on_3"], 1.0);
    let old_q = &plugin_processors::eq::legacy::targets()[2 * 7 + 5];
    assert_eq!(eq_dsp_q(p["q_3"]), f64::from(old_q.modulated(0.707, 0.0)));
    assert_eq!(p["gain_scale"], 50.0);
    // Every band's on is written (the contract starts bands 1 and 2 on);
    // only the band it named carries the rest.
    for band in 1..=24 {
        assert_eq!(p[&format!("on_{band}")], if band == 3 { 1.0 } else { 0.0 }, "on_{band}");
    }
    assert!(!p.contains_key("freq_1") && !p.contains_key("output_gain"));
    assert_eq!(p.len(), 24 + 5 + 1, "every on, band 3's five, the scale: {p:?}");
}

/// The contract's Q mapping, as the engine plays it.
fn eq_dsp_q(q: f64) -> f64 {
    q * core::f64::consts::FRAC_1_SQRT_2
}

#[test]
fn a_new_id_beside_an_old_one_wins() {
    let mut block = BlockSpec::signal("b", "eq");
    block.params.insert("band.2.freq".into(), 300.0);
    block.params.insert("freq_2".into(), 900.0);
    let upgraded = upgrade(&preset(block, Vec::new()));
    assert_eq!(upgraded.lanes[0].blocks[0].params["freq_2"], 900.0);
}

#[test]
fn a_new_or_another_faces_block_is_left_alone() {
    let mut new = BlockSpec::signal("b", "eq");
    new.params.insert("freq_2".into(), 900.0);
    let chain = preset(new, Vec::new());
    assert_eq!(upgrade(&chain), chain);
    // A face's controls aren't the engine's ids, whatever they're called.
    let mut face = BlockSpec::signal("b", "eq");
    face.algorithm = Some("channel".into());
    face.params.insert("low_cut".into(), 80.0);
    let chain = preset(face, Vec::new());
    assert_eq!(upgrade(&chain), chain);
    // A new block's Scale is a percentage, not the old factor.
    let mut scaled = BlockSpec::signal("b", "eq");
    scaled.params.insert("gain_scale".into(), 50.0);
    let chain = preset(scaled, Vec::new());
    assert_eq!(upgrade(&chain), chain);
    // Another family's `output` isn't the EQ's.
    let mut comp = BlockSpec::signal("b", "comp");
    comp.params.insert("output".into(), 3.0);
    let chain = preset(comp, Vec::new());
    assert_eq!(upgrade(&chain), chain);
}

#[test]
fn a_macro_on_an_old_id_follows_it() {
    let mut block = BlockSpec::signal("b", "eq");
    block.params.insert("band.4.q".into(), 2.0);
    block.params.insert("output".into(), -3.0);
    let chain = preset(
        block,
        macros(vec![
            target("band.4.q", MacroMode::Set, 0.5, 4.0),
            target("output", MacroMode::Modulate, -0.1, 0.1),
            target("band.4.gain", MacroMode::Set, -6.0, 6.0),
        ]),
    );
    let upgraded = upgrade(&chain);
    let targets = &upgraded.macros[0].targets;
    assert_eq!(targets[0].param, "q_4");
    assert_eq!(targets[0].min, dsp_core::num::narrow(plugin_processors::eq::legacy::q(0.5)));
    assert_eq!(targets[0].max, dsp_core::num::narrow(plugin_processors::eq::legacy::q(4.0)));
    // An offset is a position along the range: kept as it was.
    assert_eq!(
        (targets[1].param.as_str(), targets[1].min, targets[1].max),
        ("output_gain", -0.1, 0.1)
    );
    // A gain is a gain.
    assert_eq!((targets[2].param.as_str(), targets[2].min, targets[2].max), ("gain_4", -6.0, 6.0));
}

#[test]
fn a_macro_on_an_old_id_says_its_block_is_old() {
    // An old block at its defaults (every band off), known by its macro.
    let chain = preset(
        BlockSpec::signal("b", "eq"),
        macros(vec![target("band.2.gain", MacroMode::Set, -6.0, 6.0)]),
    );
    let upgraded = upgrade(&chain);
    let p = params(&upgraded.lanes[0].blocks[0]);
    assert_eq!((p["on_1"], p["on_2"]), (0.0, 0.0));
    assert_eq!(upgraded.macros[0].targets[0].param, "gain_2");
}

#[cfg(feature = "nam")]
#[test]
fn an_old_nam_blocks_trims_are_the_contracts() {
    let mut block = BlockSpec::signal("b", "nam");
    block.params.insert("input".into(), 6.0);
    block.params.insert("output".into(), -4.5);
    let chain = preset(block, macros(vec![target("input", MacroMode::Set, -12.0, 12.0)]));
    let upgraded = upgrade(&chain);
    let p = params(&upgraded.lanes[0].blocks[0]);
    assert_eq!(p, BTreeMap::from([("input_db".into(), 6.0), ("output_db".into(), -4.5)]));
    let t = &upgraded.macros[0].targets[0];
    assert_eq!((t.param.as_str(), t.min, t.max), ("input_db", -12.0, 12.0));
}

#[test]
fn a_fallback_is_read_too() {
    let mut fallback = BlockSpec::signal("b", "eq");
    fallback.params.insert("band.1.used".into(), 1.0);
    let mut block = BlockSpec::signal("b", "comp");
    block.fallback = Some(alloc::boxed::Box::new(fallback));
    let upgraded = upgrade(&preset(block, Vec::new()));
    let p = params(upgraded.lanes[0].blocks[0].fallback.as_deref().expect("its fallback"));
    assert_eq!(p["on_1"], 1.0);
}
