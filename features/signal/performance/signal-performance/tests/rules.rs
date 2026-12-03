//! What each press and action does.

use signal_performance::{Outcome, PatchId, PerformAction, PerformError, Playing, Profile, StackId, Switch, worship_bass};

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
    let mut profile = worship_bass();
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
    let mut profile = worship_bass();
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
    let mut profile = worship_bass();
    let before = profile.clone();
    assert_eq!(profile.apply(PerformAction::Hold { switch: 3 }), Ok(Outcome::Nothing));
    assert_eq!(profile, before);
}

#[test]
fn tap_tempo_and_tuner() {
    let mut profile = worship_bass();
    assert_eq!(profile.apply(PerformAction::Hold { switch: 4 }), Ok(Outcome::Tap));
    assert_eq!(profile.apply(PerformAction::Hold { switch: 1 }), Ok(Outcome::Tuner));
}

#[test]
fn unknown_stack_patch_or_switch_is_refused() {
    let mut profile = worship_bass();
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
    let mut profile = worship_bass();
    let held = Ok(Outcome::Toggle { block: "boost".into() });
    assert_eq!(profile.apply(PerformAction::Hold { switch: 0 }), held);
    assert_eq!(profile.apply(PerformAction::Press { switch: 0, hold: true }), held);
}

#[test]
fn validate_catches_a_switch_naming_a_missing_stack() {
    let mut profile = worship_bass();
    profile.switches.main[2] = Switch::Stack(id("octaver"));
    assert_eq!(profile.validate(), Err(PerformError::NoStack(id("octaver"))));
}

#[test]
fn validate_catches_duplicates_and_a_missing_playing_patch() {
    let mut profile = worship_bass();
    profile.stacks[1].id = id("clean");
    assert_eq!(profile.validate(), Err(PerformError::DuplicateStack(id("clean"))));
    let mut profile = worship_bass();
    profile.playing = playing("clean", "gone");
    assert!(profile.validate().is_err());
}

#[test]
fn save_then_load_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profiles/Worship Bass.json");
    let mut profile = three_cleans();
    profile.apply(tap(0)).unwrap();
    profile.save(&path).unwrap();
    assert!(!path.with_extension("json.tmp").exists());
    assert_eq!(Profile::load(&path).unwrap(), profile);
}

#[test]
fn worship_bass_validates() {
    let profile = worship_bass();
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
fn profile_path_is_under_home() {
    let path = signal_performance::profile_path("Worship Bass");
    assert!(path.starts_with(signal_performance::home().join("profiles")));
    assert!(path.ends_with("Worship Bass.json"));
}
