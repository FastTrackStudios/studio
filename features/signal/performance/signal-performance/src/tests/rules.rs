//! What each press and action does.

extern crate std;
use std::prelude::rust_2024::*;
use std::vec;

use crate::{Outcome, PatchId, PerformAction, PerformError, Playing, Profile, StackId, Switch, worship_bass, worship_guitar};

/// Where the starter's captures are, made up.
const CAPTURES: &str = "/signal/captures";

fn id(s: &str) -> StackId {
    StackId(s.into())
}

fn playing(stack: &str, patch: &str) -> Playing {
    Playing {
        stack: id(stack),
        patch: PatchId(patch.into()),
    }
}

/// The starter, with Clean holding three patches.
fn three_cleans() -> Profile {
    let mut profile = worship_bass(CAPTURES);
    let clean = &mut profile.stacks[0];
    for n in ["clean-2", "clean-3"] {
        let mut patch = clean.patches[0].clone();
        patch.id = PatchId(n.into());
        clean.patches.push(patch);
    }
    profile
}

fn tap(switch: usize) -> PerformAction {
    PerformAction::Press { switch, hold: false }
}

#[test]
fn a_stack_press_plays_its_patch() {
    let mut profile = worship_bass(CAPTURES);
    assert_eq!(profile.apply(tap(1)), Ok(Outcome::Play(playing("moog", "moog"))));
    assert_eq!(profile.playing_patch().name, "Moog");
    assert_eq!(profile.apply(tap(4)), Ok(Outcome::Play(playing("flame", "flame"))));
}

#[test]
fn pressing_the_playing_stack_cycles_its_patches_and_wraps() {
    let mut profile = three_cleans();
    assert_eq!(profile.apply(tap(0)), Ok(Outcome::Play(playing("clean", "clean-2"))));
    assert_eq!(profile.apply(tap(0)), Ok(Outcome::Play(playing("clean", "clean-3"))));
    assert_eq!(profile.apply(tap(0)), Ok(Outcome::Play(playing("clean", "clean"))));
}

#[test]
fn another_stack_and_back_plays_the_patch_it_left_on() {
    let mut profile = three_cleans();
    profile.apply(tap(0)).unwrap();
    profile.apply(tap(1)).unwrap();
    assert_eq!(profile.apply(tap(0)), Ok(Outcome::Play(playing("clean", "clean-2"))));
}

#[test]
fn play_patch_becomes_the_stacks_playing_patch() {
    let mut profile = three_cleans();
    let action = PerformAction::PlayPatch {
        stack: id("clean"),
        patch: PatchId("clean-3".into()),
    };
    profile.apply(action).unwrap();
    profile.apply(PerformAction::PlayStack { stack: id("moog") }).unwrap();
    assert_eq!(
        profile.apply(PerformAction::PlayStack { stack: id("clean") }),
        Ok(Outcome::Play(playing("clean", "clean-3")))
    );
}

#[test]
fn an_empty_switch_does_nothing() {
    let mut profile = worship_bass(CAPTURES);
    let before = profile.clone();
    assert_eq!(profile.apply(PerformAction::Hold { switch: 3 }), Ok(Outcome::Nothing));
    assert_eq!(profile, before);
}

#[test]
fn tap_tempo_and_tuner() {
    let mut profile = worship_bass(CAPTURES);
    assert_eq!(profile.apply(PerformAction::Hold { switch: 4 }), Ok(Outcome::Tap));
    assert_eq!(profile.apply(PerformAction::Hold { switch: 1 }), Ok(Outcome::Tuner));
}

#[test]
fn a_song_switch_asks_for_the_next_song_and_changes_nothing() {
    let mut profile = worship_bass(CAPTURES);
    profile.switches.hold[2] = Switch::Song;
    profile.switches.main[3] = Switch::Song;
    let before = profile.clone();
    assert_eq!(profile.apply(PerformAction::Hold { switch: 2 }), Ok(Outcome::Song));
    assert_eq!(profile.apply(PerformAction::Press { switch: 3, hold: false }), Ok(Outcome::Song));
    assert_eq!(profile, before, "the rig only says so: the app steps the set");
}

#[test]
fn unknown_stack_patch_or_switch_is_refused() {
    let mut profile = worship_bass(CAPTURES);
    assert_eq!(
        profile.apply(PerformAction::PlayStack { stack: id("bass-synth") }),
        Err(PerformError::NoStack(id("bass-synth")))
    );
    let action = PerformAction::PlayPatch {
        stack: id("clean"),
        patch: PatchId("nope".into()),
    };
    assert_eq!(
        profile.apply(action),
        Err(PerformError::NoPatch {
            stack: id("clean"),
            patch: PatchId("nope".into())
        })
    );
    assert_eq!(profile.apply(tap(5)), Err(PerformError::NoSwitch(5)));
    assert_eq!(profile.playing, playing("clean", "clean"));
}

#[test]
fn the_hold_row_toggles_the_block() {
    let mut profile = worship_bass(CAPTURES);
    let held = Ok(Outcome::Toggle { block: "boost".into() });
    assert_eq!(profile.apply(PerformAction::Hold { switch: 0 }), held);
    assert_eq!(profile.apply(PerformAction::Press { switch: 0, hold: true }), held);
}

#[test]
fn validate_catches_a_switch_naming_a_missing_stack() {
    let mut profile = worship_bass(CAPTURES);
    profile.switches.main[2] = Switch::Stack(id("octaver"));
    assert_eq!(profile.validate(), Err(PerformError::NoStack(id("octaver"))));
}

#[test]
fn validate_catches_duplicates_and_a_missing_playing_patch() {
    let mut profile = worship_bass(CAPTURES);
    profile.stacks[1].id = id("clean");
    assert_eq!(profile.validate(), Err(PerformError::DuplicateStack(id("clean"))));
    let mut profile = worship_bass(CAPTURES);
    profile.playing = playing("clean", "gone");
    assert!(profile.validate().is_err());
}

#[test]
fn worship_bass_validates() {
    let profile = worship_bass(CAPTURES);
    assert_eq!(profile.validate(), Ok(()));
    let names: Vec<&str> = profile.stacks.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Clean", "Moog", "Crunch", "Drive", "FLAME"]);
    assert!(
        profile
            .stacks
            .iter()
            .all(|s| s.patches[0].chain.lanes[0].blocks.iter().any(|b| b.id == "boost" && b.bypass))
    );
}

#[test]
fn a_macro_moves_its_blocks_and_starts_where_they_are() {
    let mut profile = worship_bass(CAPTURES);
    profile.apply(PerformAction::PlayStack { stack: id("flame") }).unwrap();
    let chain = &profile.playing_patch().chain;
    let names: Vec<&str> = chain.macros.iter().map(|knob| knob.name.as_str()).collect();
    assert_eq!(
        names,
        ["Gate", "Comp", "Pitch", "Drive", "Boost", "Output"],
        "FLAME has the synth and the Kilt"
    );
    // Where the gate is now: -60 dBFS, a quarter of -70..-30.
    let gate = chain.macros.iter().find(|knob| knob.name == "Gate").unwrap();
    assert!((gate.value.get() - 0.25).abs() < 1e-6, "{}", gate.value.get());
    let moved = profile.set_macro("Drive", 0.5).unwrap();
    assert_eq!(moved, vec![("kilt".to_owned(), "input_db".to_owned(), 6.0)]);
    let kilt = profile.playing_patch().chain.lanes[0]
        .blocks
        .iter()
        .find(|b| b.id == "kilt")
        .unwrap();
    assert_eq!(kilt.params.get("input_db"), Some(&6.0), "kept in the profile");
    assert!(profile.set_macro("Nope", 0.5).is_err());
    let clean = &worship_bass(CAPTURES).stacks[0].patches[0].chain;
    assert!(
        clean.macros.iter().all(|knob| knob.name != "Drive" && knob.name != "Pitch"),
        "Clean has no Kilt or synth"
    );
}

#[test]
fn an_old_profile_is_filled_in_and_nothing_it_has_changes() {
    let mut old = worship_bass(CAPTURES);
    for patch in old.stacks.iter_mut().flat_map(|stack| stack.patches.iter_mut()) {
        patch.chain.macros.clear();
        for block in patch.chain.lanes[0].blocks.iter_mut() {
            if block.id == "gate" {
                block.params.clear();
            }
            if block.id == "comp" {
                block.params.insert("threshold".into(), -25.0);
            }
        }
    }
    assert!(old.fill_in());
    let flame = old.stacks.iter().find(|stack| stack.id.0 == "flame").unwrap();
    let blocks = &flame.patches[0].chain.lanes[0].blocks;
    assert_eq!(
        blocks.iter().find(|b| b.id == "gate").unwrap().params.get("threshold"),
        Some(&-60.0)
    );
    assert_eq!(
        blocks.iter().find(|b| b.id == "comp").unwrap().params.get("threshold"),
        Some(&-25.0),
        "his edit kept"
    );
    let comp = flame.patches[0].chain.macros.iter().find(|knob| knob.name == "Comp").unwrap();
    assert!((comp.value.get() - 25.0 / 36.0).abs() < 1e-6, "the knob starts at his value");
    assert!(!old.fill_in(), "nothing more to fill");
}

#[test]
fn worship_guitar_validates() {
    let profile = worship_guitar(CAPTURES);
    assert_eq!(profile.validate(), Ok(()));
    assert_eq!(profile.name, "Worship Guitar");
    let names: Vec<&str> = profile.stacks.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Clean", "Crunch", "Drive", "Lead", "Ambient"]);
    let patches: Vec<&str> = profile.stacks.iter().flat_map(|s| &s.patches).map(|p| p.name.as_str()).collect();
    assert_eq!(
        patches,
        [
            "Clean",
            "Clean Verb",
            "Clean Dry",
            "Crunch",
            "Crunch Dotted",
            "Drive",
            "Drive Dotted",
            "Lead",
            "Lead Quarter",
            "Ambient",
            "Swells"
        ]
    );
    for patch in profile.stacks.iter().flat_map(|s| &s.patches) {
        let chain = &patch.chain;
        let blocks = &chain.lanes[0].blocks;
        assert!(blocks.iter().any(|b| b.id == "boost" && b.bypass), "{}: the boost, off", patch.name);
        assert!(
            blocks
                .iter()
                .filter_map(|b| b.state.as_deref())
                .all(|state| state.starts_with(CAPTURES)),
            "{}: its amp under the captures",
            patch.name
        );
        assert_eq!(
            chain.macros.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
            crate::macros::NAMES,
            "{}",
            patch.name
        );
        for knob in &chain.macros {
            assert!((0.0..=1.0).contains(&knob.value.get()), "{} {}", patch.name, knob.name);
            for target in &knob.targets {
                assert!(
                    blocks.iter().any(|b| b.id == target.block),
                    "{} {}: no block {}",
                    patch.name,
                    knob.name,
                    target.block
                );
                assert!(
                    target.min.is_finite() && target.max.is_finite() && target.min != target.max,
                    "{} {}",
                    patch.name,
                    knob.name
                );
            }
        }
    }
    let clean = &profile.stacks[0].patches[0].chain;
    let names: Vec<&str> = clean.macros.iter().map(|knob| knob.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Gate", "Pre-Comp", "Pitch", "Drive", "Gain", "Tone", "Comp", "Mod", "Motion", "Boost", "Delay", "Reverb", "Space", "Clarity",
            "Width", "Output"
        ]
    );
    let delay = clean.macros.iter().find(|knob| knob.name == "Delay").unwrap();
    assert!((delay.value.get() - 0.5).abs() < 1e-6, "a wet knob rests in the middle");
}

#[test]
fn the_guitar_hold_row_boosts_tunes_and_taps() {
    let mut profile = worship_guitar(CAPTURES);
    assert_eq!(
        profile.apply(PerformAction::Hold { switch: 0 }),
        Ok(Outcome::Toggle { block: "boost".into() })
    );
    assert_eq!(profile.apply(PerformAction::Hold { switch: 1 }), Ok(Outcome::Tuner));
    assert_eq!(profile.apply(PerformAction::Hold { switch: 4 }), Ok(Outcome::Tap));
    assert_eq!(
        profile.apply(tap(0)),
        Ok(Outcome::Play(playing("clean", "clean-verb"))),
        "Clean again: its next patch"
    );
    let moved = profile.set_macro("Tone", 1.0).unwrap();
    // Old Signal's tilt: the top band up 9 dB as the bottom one comes down.
    assert_eq!(
        moved,
        vec![
            ("ampeq".to_owned(), "gain_2".to_owned(), 9.0),
            ("ampeq".to_owned(), "gain_1".to_owned(), -9.0)
        ]
    );
}

#[test]
fn old_signals_knobs_at_rest_leave_every_starter_patch_as_it_sounds() {
    let profile = crate::worship_guitar(CAPTURES);
    for patch in profile.stacks.iter().flat_map(|s| &s.patches) {
        let blocks: Vec<&signal::Block> = patch.chain.lanes.iter().flat_map(|l| &l.blocks).collect();
        for knob in &patch.chain.macros {
            for target in &knob.targets {
                let block = blocks.iter().find(|b| b.id == target.block).unwrap();
                let now = block.params[&target.param];
                let at = f64::from(target.at(knob.value));
                assert!(
                    (at - now).abs() < 1e-4,
                    "{} {}: {} {} at rest is {at}, the patch has {now}",
                    patch.name,
                    knob.name,
                    target.block,
                    target.param
                );
            }
        }
    }
}

#[test]
fn turning_delay_moves_the_delays_feedback_and_mix() {
    let mut profile = crate::worship_guitar(CAPTURES);
    let patch = profile.playing.clone();
    let blocks = profile
        .stacks
        .iter()
        .flat_map(|s| &s.patches)
        .find(|p| p.id == patch.patch)
        .unwrap()
        .chain
        .lanes[0]
        .blocks
        .clone();
    let delay = blocks.iter().find(|b| b.id == "delay").unwrap();
    let knob = profile
        .playing_patch()
        .chain
        .macros
        .iter()
        .find(|m| m.name == "Delay")
        .unwrap()
        .clone();
    assert!(knob.targets.iter().any(|t| t.block == "delay" && t.param == "mix"), "{knob:?}");
    let moved = profile.set_macro("Delay", 1.0).unwrap();
    let mix = moved.iter().find(|(b, p, _)| b == "delay" && p == "mix").unwrap().2;
    assert!(
        mix > delay.params["mix"],
        "full Delay: more of the delay ({mix} over {})",
        delay.params["mix"]
    );
    let saved = profile.playing_patch().chain.lanes[0]
        .blocks
        .iter()
        .find(|b| b.id == "delay")
        .unwrap()
        .params["mix"];
    assert!((saved - mix).abs() < 1e-6, "the profile keeps it");
}

#[test]
fn an_old_saved_position_turns_its_knob_and_its_targets() {
    let mut chain = crate::worship_guitar(CAPTURES).stacks[0].patches[0].chain.clone();
    let before = chain.lanes[0].blocks.iter().find(|b| b.id == "limit").unwrap().params["in_gain"];
    assert!(crate::macros::set_offset(&mut chain, "output", 0.5));
    let after = chain.lanes[0].blocks.iter().find(|b| b.id == "limit").unwrap().params["in_gain"];
    assert!(
        (after - before - 3.0).abs() < 1e-4,
        "half way up: +3 of its ±6 dB ({before} → {after})"
    );
    assert!(!crate::macros::set_offset(&mut chain, "nope", 0.5));
}

#[test]
fn a_guitar_profile_saved_with_the_bass_knobs_gets_old_signals_sixteen_and_the_bass_keeps_its_own() {
    let mut guitar = worship_guitar(CAPTURES);
    for patch in guitar.stacks.iter_mut().flat_map(|s| s.patches.iter_mut()) {
        // What an earlier build filled in: the bass's knobs a guitar chain had.
        patch
            .chain
            .macros
            .retain(|m| ["Gate", "Comp", "Boost", "Output"].contains(&m.name.as_str()));
    }
    let before = guitar.clone();
    assert!(guitar.fill_in());
    let names: Vec<&str> = guitar.playing_patch().chain.macros.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, crate::macros::NAMES);
    assert_eq!(guitar.blocks(), before.blocks(), "the sound as it was");
    let mut bass = worship_bass(CAPTURES);
    let kept = bass.clone();
    let _ = bass.fill_in();
    assert_eq!(bass.playing_patch().chain.macros, kept.playing_patch().chain.macros);
}
