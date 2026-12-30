//! Macros through a middle: no change until one is turned, no jump after a
//! parameter was set by hand, and what reaches outside the chain.

use alloc::vec;
use alloc::vec::Vec;

use parameters::{Normalized, Taper};

use crate::*;

fn half() -> Normalized {
    Normalized::new(0.5)
}

fn knob(at: f64) -> Normalized {
    Normalized::new(at)
}

/// A compressor's threshold from -10 at 0 to -50 at 1, at -20 with the knob
/// at `at`.
fn threshold(at: Normalized) -> MacroTarget {
    MacroTarget {
        lane: MAIN.into(),
        block: "1".into(),
        param: "threshold".into(),
        min: -10.0,
        max: -50.0,
        middle: Some(Middle { knob: at, value: -20.0 }),
        ..MacroTarget::default()
    }
}

fn chain(targets: Vec<MacroTarget>, value: Normalized) -> Chain {
    let comp = Block::signal("1", "comp").param("threshold", -20.0);
    let eq = Block::signal("2", "eq").param("gain_3", 0.0).param("on_3", 0.0);
    Chain {
        macros: vec![Macro {
            name: "Punch".into(),
            targets,
            value,
            ..Macro::default()
        }],
        ..Chain::serial("Kick", vec![comp, eq])
    }
}

fn turn(chain: &Chain, to: f64) -> Chain {
    chain
        .apply(&ChainAction::SetMacro {
            name: "Punch".into(),
            value: knob(to),
        })
        .expect("it turns")
}

fn now(chain: &Chain, block: &str, param: &str) -> f64 {
    chain.lanes[0].block(block).expect("there").params[param]
}

/// Asked for in any order: the ends are the ends, the middle is the very
/// value it was made at, and it never turns back on the way.
#[test]
fn it_goes_from_end_to_end_through_what_was_set() {
    for (min, max, at, value, taper) in [
        (-10.0_f32, -50.0_f32, 0.25, -20.1, Taper::Linear),
        (0.0, 20.0, 0.5, 3.7, Taper::Linear),
        (50.0, 800.0, 0.3, 123.456, Taper::Logarithmic),
        (800.0, 50.0, 0.7, 123.456, Taper::Logarithmic),
        (0.0, 1.0, 0.0, 0.0, Taper::Linear),
        (0.0, 1.0, 1.0, 1.0, Taper::Linear),
    ] {
        let target = MacroTarget {
            min,
            max,
            taper,
            middle: Some(Middle { knob: knob(at), value }),
            ..MacroTarget::default()
        };
        assert_eq!(target.value_at(knob(at)).to_bits(), value.to_bits(), "{target:?}");
        let near = |a: f64, b: f32| (a - f64::from(b)).abs() < 1e-3;
        assert!(near(target.value_at(Normalized::MIN), min) || at == 0.0, "{target:?}");
        assert!(near(target.value_at(Normalized::MAX), max) || at == 1.0, "{target:?}");
        let path: Vec<f64> = (0..=100).map(|n| target.value_at(knob(f64::from(n) / 100.0))).collect();
        let up = max > min;
        assert!(
            path.windows(2).all(|two| if up { two[0] <= two[1] } else { two[0] >= two[1] }),
            "{target:?}: {path:?}"
        );
    }
}

/// A value past an end by hand is that end: a knob that only makes a thing
/// louder can't start by making it quieter.
#[test]
fn a_value_past_an_end_is_that_end() {
    let target = MacroTarget {
        middle: Some(Middle {
            knob: half(),
            value: -60.0,
        }),
        ..threshold(half())
    };
    assert_eq!(target.value_at(half()), -60.0);
    assert_eq!(target.value_at(Normalized::MAX), -60.0);
    assert_eq!(target.value_at(Normalized::MIN), -10.0);
}

#[test]
fn putting_one_in_changes_no_parameter() {
    let before = chain(Vec::new(), Normalized::MIN);
    let macros = Macro {
        name: "Weight".into(),
        targets: vec![threshold(knob(0.25))],
        value: knob(0.25),
        ..Macro::default()
    };
    let put = |knob: Macro, at| before.apply(&ChainAction::PutMacro { knob, at });
    let after = put(macros.clone(), None).expect("put in");
    assert_eq!(after.lanes, before.lanes);
    assert_eq!(after.macros.last(), Some(&macros));
    assert!(after.macros_are_in_the_values());
    assert_eq!(
        after.clone().with_running_macros().macros.len(),
        1,
        "one with no targets is the owner's own"
    );
    let names = |chain: &Chain| chain.macros.iter().map(|knob| knob.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&put(macros.clone(), Some(0)).expect("put in")), ["Weight", "Punch"]);
    // One of that name is replaced where it is.
    let named = Macro {
        name: "Punch".into(),
        ..macros.clone()
    };
    let replaced = after.apply(&ChainAction::PutMacro { knob: named, at: None }).expect("put in");
    assert_eq!(names(&replaced), ["Punch", "Weight"]);
    assert_eq!(replaced.macros[0].targets.len(), 1);
    let moved = replaced
        .apply(&ChainAction::MoveMacro {
            name: "Punch".into(),
            to: 1,
        })
        .expect("moved");
    assert_eq!(names(&moved), ["Weight", "Punch"]);
    // Two targets on one parameter, a block that isn't there, a value that
    // is no number.
    let twice = Macro {
        targets: vec![threshold(half()), threshold(half())],
        ..macros.clone()
    };
    assert!(matches!(put(twice, None), Err(SignalError::TargetExists { .. })));
    let gone = Macro {
        targets: vec![MacroTarget {
            block: "9".into(),
            ..threshold(half())
        }],
        ..macros.clone()
    };
    assert!(matches!(put(gone, None), Err(SignalError::NoSuchBlock { .. })));
    let endless = Macro {
        targets: vec![MacroTarget {
            middle: Some(Middle {
                knob: half(),
                value: f64::NAN,
            }),
            ..threshold(half())
        }],
        ..macros
    };
    assert!(put(endless, None).is_err());
}

/// Turned where it is, nothing moves; turned away and back, the value is the
/// one that was there, to the bit.
#[test]
fn turned_back_it_is_what_it_was() {
    let before = chain(vec![threshold(knob(0.25))], knob(0.25));
    assert_eq!(turn(&before, 0.25), before);
    let away = turn(&before, 0.9);
    assert!(now(&away, "1", "threshold") < -40.0);
    assert_eq!(turn(&away, 0.25), before);
}

/// The threshold set by hand while the knob is somewhere: the next turn goes
/// on from that value, and that's what the knob comes back to there.
#[test]
fn a_parameter_set_by_hand_moves_the_middle() {
    let turned = turn(&chain(vec![threshold(knob(0.25))], knob(0.25)), 0.5);
    let by_hand = turned
        .apply(&ChainAction::SetBlockParameter {
            layer: MAIN.into(),
            block: "1".into(),
            parameter: "threshold".into(),
            value: -12.0,
        })
        .expect("set");
    assert_eq!(by_hand.macros, turned.macros, "setting it knows nothing of macros");
    let nudged = turn(&by_hand, 0.501);
    assert!(
        (now(&nudged, "1", "threshold") - -12.0).abs() < 0.1,
        "no jump: {}",
        now(&nudged, "1", "threshold")
    );
    assert_eq!(now(&turn(&nudged, 0.5), "1", "threshold"), -12.0);
    assert_eq!(now(&turn(&nudged, 1.0), "1", "threshold"), -50.0);
    assert_eq!(now(&turn(&nudged, 0.0), "1", "threshold"), -10.0);
}

/// A value that went through a 32-bit float on its way isn't one set by
/// hand.
#[test]
fn a_rounded_value_is_not_a_new_middle() {
    let mut turned = turn(&chain(vec![threshold(knob(0.25))], knob(0.25)), 0.613);
    let rounded = now(&turned, "1", "threshold") as f32;
    turned.lanes[0].blocks[0].params.insert("threshold".into(), f64::from(rounded));
    assert_eq!(
        turn(&turned, 0.7).macros[0].targets[0].middle,
        Some(Middle {
            knob: knob(0.25),
            value: -20.0
        })
    );
}

/// An EQ band that isn't on, with what a band taken away left behind: on
/// with the first turn, at its frequency and from no gain at all; turned
/// back, everything is as it was.
#[test]
fn a_band_that_is_off_comes_on_with_the_first_turn() {
    let apart = |param: &str, min: f32, max: f32, was: f64| MacroTarget {
        block: "2".into(),
        param: param.into(),
        min,
        max,
        middle: Some(Middle { knob: half(), value: was }),
        apart: true,
        ..threshold(half())
    };
    let targets = vec![
        apart("gain_3", -12.0, 12.0, 4.0),
        apart("on_3", 1.0, 1.0, 0.0),
        apart("freq_3", 95.0, 95.0, 400.0),
    ];
    let mut before = chain(targets, half());
    before.lanes[0].blocks[1]
        .params
        .extend([("gain_3".into(), 4.0), ("freq_3".into(), 400.0)]);
    let band = |chain: &Chain| ["gain_3", "on_3", "freq_3"].map(|param| now(chain, "2", param));
    for (to, gain) in [(0.0, -12.0), (0.25, -6.0), (0.75, 6.0), (1.0, 12.0)] {
        assert_eq!(band(&turn(&before, to)), [gain, 1.0, 95.0], "{to}");
    }
    assert!(now(&turn(&before, 0.501), "2", "gain_3").abs() < 0.1, "it starts from nothing");
    assert_eq!(turn(&turn(&before, 0.7), 0.5), before);
    // Its frequency and its gain moved by hand are the owner's.
    let mut by_hand = turn(&before, 0.75);
    by_hand.lanes[0].blocks[1]
        .params
        .extend([("gain_3".into(), 2.0), ("freq_3".into(), 80.0)]);
    let on = turn(&by_hand, 0.751);
    let [gain, on_3, freq] = band(&on);
    assert!((gain - 2.0).abs() < 0.1, "no jump: {gain}");
    assert_eq!([on_3, freq], [1.0, 80.0]);
    // Switched off by hand, the next turn is heard.
    by_hand.lanes[0].blocks[1].params.insert("on_3".into(), 0.0);
    assert_eq!(now(&turn(&by_hand, 0.8), "2", "on_3"), 1.0);
}

/// Another track's effect and a strip's own control: kept by the chain,
/// answered as something to set, and never taken for a block of its own.
#[test]
fn what_is_outside_is_said_not_set() {
    let theirs = MacroTarget {
        on: Some(Owner::Track(7)),
        ..threshold(half())
    };
    let width = MacroTarget {
        param: "width".into(),
        min: 0.0,
        max: 2.0,
        middle: Some(Middle { knob: half(), value: 1.0 }),
        ..MacroTarget::default()
    };
    let before = chain(vec![theirs.clone(), width.clone()], half());
    assert!(before.macros_are_in_the_values());
    let turned = before
        .turned("Punch", knob(1.0), |target| Some(if target.is_strip() { 1.0 } else { -20.0 }))
        .expect("turned");
    assert_eq!(turned.chain.lanes, before.lanes, "its own block 1 isn't theirs");
    let set: Vec<(bool, f64)> = turned.outside.iter().map(|(target, to)| (target.is_strip(), *to)).collect();
    assert_eq!(set, [(false, -50.0), (true, 2.0)]);
    // One that's gone is left out.
    let half = before
        .turned("Punch", knob(1.0), |target| target.is_strip().then_some(1.0))
        .expect("turned");
    assert_eq!(half.outside.len(), 1);
    // Taking out or renaming its own leaves theirs.
    let without = before
        .apply(&ChainAction::RemoveBlock {
            layer: MAIN.into(),
            block: "1".into(),
        })
        .expect("taken out");
    assert_eq!(without.macros[0].targets, [theirs.clone(), width.clone()]);
    let off = before
        .apply(&ChainAction::UnassignMacro {
            name: "Punch".into(),
            lane: MAIN.into(),
            block: "1".into(),
            param: "threshold".into(),
            on: Some(Owner::Track(7)),
        })
        .expect("let go");
    assert_eq!(off.macros[0].targets, [width]);
}

/// A copy of a folder and the tracks in it moves the copies; what wasn't
/// copied it still moves.
#[test]
fn a_copy_moves_the_copies() {
    let on = |track, block: &str| MacroTarget {
        on: Some(Owner::Track(track)),
        block: block.into(),
        ..threshold(half())
    };
    let mut copy = chain(vec![threshold(half()), on(7, "70"), on(8, "80")], half());
    copy.macros[0].shows = Some("70".into());
    copy.follow_copies(
        |block| match block {
            "1" => Some("101".into()),
            "70" => Some("170".into()),
            _ => None,
        },
        |owner| (owner == Owner::Track(7)).then_some(Owner::Track(17)),
    );
    let names: Vec<_> = copy.macros[0].targets.iter().map(|t| (t.on, t.block.as_str())).collect();
    assert_eq!(
        names,
        [(None, "101"), (Some(Owner::Track(17)), "170"), (Some(Owner::Track(8)), "80")]
    );
    assert_eq!(copy.macros[0].shows.as_deref(), Some("170"));
}

/// A chain written before macros had a middle reads and writes the same, and
/// still needs something to run it.
#[test]
fn one_written_before_is_what_it_was() {
    let written = serde_json::json!({
        "name": "Drive",
        "targets": [{"lane": "Main", "block": "1", "param": "drive", "mode": "set", "min": 0.0, "max": 1.0}],
        "value": 0.25,
    });
    let read: Macro = serde_json::from_value(written.clone()).expect("a macro");
    assert_eq!(serde_json::to_value(&read).expect("json"), written);
    let chain = Chain {
        macros: vec![read],
        ..Chain::serial("Bass", vec![Block::signal("1", "saturation")])
    };
    assert!(!chain.macros_are_in_the_values());
    assert_eq!(chain.clone().with_running_macros(), chain);
}

#[test]
fn it_goes_back_to_where_it_was_made() {
    let mut knob = chain(vec![threshold(knob(0.25))], knob(0.8)).macros.remove(0);
    assert_eq!(knob.rest(), Normalized::new(0.25));
    knob.rest = Some(Normalized::new(0.3));
    assert_eq!(knob.rest(), Normalized::new(0.3));
    assert_eq!(Macro::default().rest(), half());
}

/// An effect that isn't quite nothing even when it is set to do nothing: it
/// is off until the knob leaves its place, and off again there.
#[test]
fn a_macro_switches_its_effect_on() {
    let switch = MacroTarget {
        param: BYPASS.into(),
        min: 0.0,
        max: 0.0,
        middle: Some(Middle {
            knob: Normalized::MIN,
            value: 1.0,
        }),
        apart: true,
        ..threshold(Normalized::MIN)
    };
    let mut before = chain(vec![threshold(Normalized::MIN), switch], Normalized::MIN);
    before.lanes[0].blocks[0].bypass = true;
    let on = turn(&before, 0.1);
    assert!(!on.lanes[0].blocks[0].bypass);
    assert!(!on.lanes[0].blocks[0].params.contains_key(BYPASS), "its switch is no parameter");
    assert_eq!(turn(&on, 0.0), before);
}

/// Loudest in the middle, a compressor is brought back by a make-up that is
/// lower there than at either end.
#[test]
fn a_bend_goes_the_same_way_on_both_sides() {
    let makeup = |bend| MacroTarget {
        param: "makeup".into(),
        min: 5.5,
        max: 4.5,
        middle: Some(Middle { knob: half(), value: 1.0 }),
        bend,
        ..threshold(half())
    };
    let ends = |target: MacroTarget| [0.0, 0.25, 0.5, 0.75, 1.0].map(|at| target.value_at(knob(at)));
    assert_eq!(ends(makeup(true)), [5.5, 3.25, 1.0, 2.75, 4.5]);
    assert_eq!(ends(makeup(false))[4], 1.0, "else the ends hold the middle between them");
}

/// Two macros on one output gain: each adds its own, in any order, over a
/// gain somebody sets in between.
#[test]
fn macros_that_add_share_a_parameter() {
    let mut before = chain(Vec::new(), half());
    before.lanes[0].blocks[0].params.insert("makeup".into(), 2.0);
    let adds = |name: &str, by: f32| Macro {
        name: name.into(),
        targets: vec![MacroTarget {
            param: "makeup".into(),
            min: 2.0 - by,
            max: 2.0 + by,
            middle: Some(Middle { knob: half(), value: 2.0 }),
            offset: true,
            ..threshold(half())
        }],
        value: half(),
        ..Macro::default()
    };
    before.macros = vec![adds("Weight", 1.0), adds("Air", 3.0)];
    let to = |chain: &Chain, name: &str, at: f64| {
        let name = name.into();
        chain.apply(&ChainAction::SetMacro { name, value: knob(at) }).expect("it turns")
    };
    let gain = |chain: &Chain| now(chain, "1", "makeup");
    let near = |a: f64, b: f64| (a - b).abs() < 1e-5;
    let both = to(&to(&before, "Weight", 1.0), "Air", 1.0);
    let other = to(&to(&before, "Air", 1.0), "Weight", 1.0);
    assert!(
        near(gain(&both), 6.0) && near(gain(&other), 6.0),
        "{} {}",
        gain(&both),
        gain(&other)
    );
    let mut by_hand = both;
    by_hand.lanes[0].blocks[0].params.insert("makeup".into(), 0.0);
    assert!(near(gain(&to(&to(&by_hand, "Weight", 0.5), "Air", 0.5)), -4.0));
}

/// A patch whose block has gone, or gone to another layer, still turns.
#[test]
fn what_is_gone_is_left_alone_and_what_moved_is_found() {
    let gone = MacroTarget {
        block: "9".into(),
        ..threshold(half())
    };
    let moved = MacroTarget {
        lane: "Another".into(),
        ..threshold(half())
    };
    let before = chain(vec![gone, moved], half());
    let turned = before.turned("Punch", knob(1.0), |_| None).expect("turned");
    let set: Vec<(&str, &str, f64)> = turned
        .inside
        .iter()
        .map(|(target, to)| (target.lane.as_str(), target.block.as_str(), *to))
        .collect();
    assert_eq!(set, [(MAIN, "1", -50.0)]);
    assert_eq!(now(&turned.chain, "1", "threshold"), -50.0);
}

/// A band the macro has for itself, off at rest: 12 dB either way at 95 Hz.
fn with_a_band() -> Chain {
    let apart = |param: &str, min: f32, max: f32, was: f64| MacroTarget {
        block: "2".into(),
        param: param.into(),
        min,
        max,
        middle: Some(Middle { knob: half(), value: was }),
        apart: true,
        ..threshold(half())
    };
    let targets = vec![
        apart("gain_3", -12.0, 12.0, 0.0),
        apart("on_3", 1.0, 1.0, 0.0),
        apart("freq_3", 95.0, 95.0, 1000.0),
    ];
    chain(targets, half())
}

fn set(chain: &mut Chain, block: usize, params: &[(&str, f64)]) {
    let params = params.iter().map(|(id, value)| ((*id).into(), *value));
    chain.lanes[0].blocks[block].params.extend(params);
}

/// Somebody draws a band of their own on the EQ, and it is the one the macro
/// had ready.
#[test]
fn a_band_switched_on_by_hand_is_where_the_macro_goes_on() {
    for hz in [1000.0, 3000.0] {
        let mut by_hand = with_a_band();
        set(&mut by_hand, 1, &[("on_3", 1.0), ("gain_3", 3.0), ("freq_3", hz)]);
        let band = |chain: &Chain| ["on_3", "freq_3", "gain_3"].map(|param| now(chain, "2", param));
        let next = turn(&by_hand, 0.501);
        let [on, freq, gain] = band(&next);
        assert_eq!([on, freq], [1.0, hz], "it stays where it was drawn");
        assert!((gain - 3.0).abs() < 0.05, "no jump: {gain}");
        assert_eq!(band(&turn(&turn(&next, 0.9), 0.5)), [1.0, hz, 3.0], "and is there again");
    }
}

/// Set by hand while it is turned up, it has a sound at the knob's middle
/// too: nothing drops out there.
#[test]
fn a_band_set_by_hand_beside_the_middle_stays_on_through_it() {
    let mut by_hand = turn(&with_a_band(), 0.75);
    set(&mut by_hand, 1, &[("gain_3", 2.0)]);
    let mut last = 2.0;
    let mut turned = by_hand;
    for step in (40..75).rev() {
        turned = turn(&turned, f64::from(step) / 100.0);
        let gain = now(&turned, "2", "gain_3");
        assert_eq!([now(&turned, "2", "on_3"), now(&turned, "2", "freq_3")], [1.0, 95.0], "at {step}");
        assert!(gain < last && last - gain < 0.5, "at {step}: {last} to {gain}");
        last = gain;
    }
}

#[test]
fn an_effect_switched_on_by_hand_is_where_its_macro_goes_on() {
    let apart = |target: MacroTarget| MacroTarget {
        middle: Some(Middle {
            knob: Normalized::MIN,
            value: target.middle.map_or(0.0, |middle| middle.value),
        }),
        apart: true,
        ..target
    };
    let switch = MacroTarget {
        param: BYPASS.into(),
        min: 0.0,
        max: 0.0,
        middle: Some(Middle {
            knob: Normalized::MIN,
            value: 1.0,
        }),
        ..threshold(half())
    };
    let mut by_hand = chain(vec![apart(threshold(half())), apart(switch)], Normalized::MIN);
    // It was off; now it isn't, and works at -30.
    set(&mut by_hand, 0, &[("threshold", -30.0)]);
    let next = turn(&by_hand, 0.01);
    assert!((now(&next, "1", "threshold") + 30.0).abs() < 0.5, "no jump");
    let back = turn(&turn(&next, 0.8), 0.0);
    assert!(!back.lanes[0].blocks[0].bypass, "whoever switched it on wants it on");
    assert_eq!(now(&back, "1", "threshold"), -30.0);
}

/// With its last effect a starting set's macro goes, and is offered again;
/// one somebody made stays.
#[test]
fn a_starting_sets_macro_goes_with_its_effect() {
    let mut before = chain(vec![threshold(half())], half());
    before.macros[0].origin = "punch".into();
    before.macros.push(Macro {
        name: "Mine".into(),
        targets: vec![threshold(half())],
        ..Macro::default()
    });
    let remove = ChainAction::RemoveBlock {
        layer: MAIN.into(),
        block: "1".into(),
    };
    let after = before.apply(&remove).expect("it is there");
    let left: Vec<(&str, usize)> = after.macros.iter().map(|knob| (knob.name.as_str(), knob.targets.len())).collect();
    assert_eq!(left, [("Mine", 0)]);
}

#[test]
fn phase_folders_with_stored_macro_values_stay_plain() {
    let mut chain = chain(vec![threshold(half())], half());
    let layer = &mut chain.lanes[0];
    layer.blocks[0].phase = Some(Phase::Tone);
    layer.blocks[0].module = Some("strip".into());
    layer.modules.push(Module {
        id: "strip".into(),
        name: "Strip".into(),
        bypass: true,
    });
    layer.trims.push(PhaseTrim {
        phase: Phase::Tone,
        gain_db: 3.0,
    });
    layer.bypass_phases.push(Phase::Tone);
    assert_eq!(chain.plain(), Some(&chain.lanes[0]));

    chain.macros[0].targets[0].middle = None;
    assert!(chain.plain().is_none());
    chain.macros[0].targets[0] = threshold(half());
    chain.lanes.push(Layer::default());
    assert!(chain.plain().is_none());
}
