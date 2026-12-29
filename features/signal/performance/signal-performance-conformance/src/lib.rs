//! The live rig's promises, as tests every implementation runs:
//!
//! ```ignore
//! signal_performance_conformance::rig_suite!(<make one>);   // Fn(&signal::Patches) -> impl LiveRig
//! signal_performance_conformance::files_suite!(<make one>); // Fn() -> impl RigFiles, each fresh and empty
//! ```
//!
//! The rig's patches are made of `eq`, `comp` and `gain` blocks: every
//! implementation can make those.

use signal::{Block, Chain, Notes};
use signal_performance::{LiveRig, PresetError, RigError, RigFiles, TUNER_WINDOW, presets::BlockPreset};

/// Two patches: `clean/one` (an EQ and a compressor) playing, and
/// `drive/one` (a gain).
fn patches() -> signal::Patches {
    signal::Patches {
        patches: vec![
            (
                "clean/one".into(),
                Chain::serial("clean", vec![Block::signal("eq", "eq"), Block::signal("comp", "comp")]),
            ),
            ("drive/one".into(), Chain::serial("drive", vec![Block::signal("gain", "gain")])),
        ],
        playing: "clean/one".into(),
    }
}

/// The patches are the rig's, in order, the one named playing first.
pub fn its_patches_are_the_ones_it_was_given<R: LiveRig>(new: impl Fn(&signal::Patches) -> R) {
    let rig = new(&patches());
    assert_eq!(rig.patches(), ["clean/one", "drive/one"]);
    assert_eq!(rig.playing(), "clean/one");
}

/// A patch it has plays; one it hasn't is refused and changes nothing.
pub fn a_patch_plays_by_its_id_and_an_unknown_one_is_refused<R: LiveRig>(new: impl Fn(&signal::Patches) -> R) {
    let rig = new(&patches());
    assert!(rig.play("drive/one"));
    assert_eq!(rig.playing(), "drive/one");
    assert!(!rig.play("no/such"));
    assert_eq!(rig.playing(), "drive/one");
}

/// Values and bypass reach a block it has; one it hasn't is refused.
pub fn values_and_bypass_reach_a_named_block_only<R: LiveRig>(new: impl Fn(&signal::Patches) -> R) {
    let rig = new(&patches());
    assert!(rig.set("clean/one", "comp", "threshold", -20.0));
    assert!(!rig.set("clean/one", "nope", "threshold", -20.0));
    assert!(!rig.set("no/such", "comp", "threshold", -20.0));
    assert_eq!(rig.bypassed("clean/one", "eq"), Some(false));
    assert!(rig.bypass("clean/one", "eq", true));
    assert_eq!(rig.bypassed("clean/one", "eq"), Some(true));
    assert_eq!(rig.bypassed("clean/one", "comp"), Some(false), "only the one named");
    assert!(!rig.bypass("clean/one", "nope", true));
    assert_eq!(rig.bypassed("clean/one", "nope"), None);
}

/// A layer it has is given the notes it plays; a layer or a patch it hasn't,
/// and notes no layer can play, are refused.
pub fn a_layers_notes_are_set_by_its_name<R: LiveRig>(new: impl Fn(&signal::Patches) -> R) {
    let given = patches();
    let layer = &given.patches[0].1.lanes[0].name;
    let rig = new(&given);
    let up = Notes {
        transpose: 12,
        ..Notes::default()
    };
    assert_eq!(rig.set_notes("clean/one", layer, &up), Ok(()));
    assert!(matches!(rig.set_notes("clean/one", "nope", &up), Err(RigError::Refused { .. })));
    assert_eq!(
        rig.set_notes("no/such", layer, &up),
        Err(RigError::NoPatch { id: "no/such".into() })
    );
    let far = Notes { transpose: 99, ..up };
    assert!(matches!(rig.set_notes("clean/one", layer, &far), Err(RigError::Refused { .. })));
}

/// A patch rebuilt is the rig's at once (its new block answers); one it
/// hasn't is refused by name.
pub fn a_patch_rebuilt_answers_with_its_new_blocks<R: LiveRig>(new: impl Fn(&signal::Patches) -> R) {
    let rig = new(&patches());
    let more = Chain::serial("drive", vec![Block::signal("gain", "gain"), Block::signal("eq", "eq")]);
    loop {
        match rig.replace_patch("drive/one", &more) {
            Ok(()) => break,
            // The audio side hasn't taken the last change: it may say so.
            Err(RigError::Busy) => std::thread::yield_now(),
            Err(other) => panic!("a patch it has, rebuilt: {other}"),
        }
    }
    assert_eq!(rig.bypassed("drive/one", "eq"), Some(false));
    assert_eq!(rig.replace_patch("no/such", &more), Err(RigError::NoPatch { id: "no/such".into() }));
}

/// The tuner's reads: never more than its window, and the peak a level.
pub fn the_tuner_and_the_meter_read_within_bounds<R: LiveRig>(new: impl Fn(&signal::Patches) -> R) {
    let rig = new(&patches());
    rig.mute_input(true);
    assert!(rig.heard().len() <= TUNER_WINDOW);
    rig.mute_input(false);
    let peak = rig.take_peak();
    assert!(peak.is_finite() && peak >= 0.0, "{peak}");
    assert!(rig.rate() > 0);
}

/// A block it can make has its parameters; the rig's blocks are known.
pub fn a_blocks_parameters_are_known<R: LiveRig>(new: impl Fn(&signal::Patches) -> R) {
    let rig = new(&patches());
    let parameters = rig
        .parameters_of(&Block::signal("comp", "comp"))
        .expect("a compressor's parameters");
    assert!(!parameters.is_empty());
}

fn preset(gain: f64) -> BlockPreset {
    BlockPreset {
        params: [("gain".to_owned(), gain)].into(),
        bypass: false,
    }
}

/// A preset saved loads as it was saved; saved over, the new one.
pub fn a_preset_saved_loads_back<F: RigFiles>(new: impl Fn() -> F) {
    let files = new();
    assert!(files.presets("eq").is_empty());
    files.save_preset("eq", "Warm", &preset(2.0)).expect("saved");
    assert_eq!(files.load_preset("eq", "Warm"), Ok(preset(2.0)));
    files.save_preset("eq", "Warm", &preset(3.0)).expect("saved over");
    assert_eq!(files.load_preset("eq", "Warm"), Ok(preset(3.0)));
    assert!(files.presets("comp").is_empty(), "by kind");
}

/// Presets are listed by name, any case.
pub fn presets_are_listed_in_order<F: RigFiles>(new: impl Fn() -> F) {
    let files = new();
    for name in ["bright", "Warm", "airy"] {
        files.save_preset("eq", name, &preset(1.0)).expect("saved");
    }
    assert_eq!(files.presets("eq"), ["airy", "bright", "Warm"]);
}

/// A rename onto a name taken is refused; a name that isn't a plain name
/// is refused.
pub fn a_taken_or_bad_name_is_refused<F: RigFiles>(new: impl Fn() -> F) {
    let files = new();
    files.save_preset("eq", "Warm", &preset(1.0)).expect("saved");
    files.save_preset("eq", "Cold", &preset(1.0)).expect("saved");
    assert_eq!(
        files.rename_preset("eq", "Warm", "Cold"),
        Err(PresetError::Taken { name: "Cold".into() })
    );
    for bad in ["", "  ", "a/b", ".hidden"] {
        assert_eq!(
            files.save_preset("eq", bad, &preset(1.0)),
            Err(PresetError::BadName { name: bad.into() }),
            "{bad:?}"
        );
    }
    files.rename_preset("eq", "Warm", "Warmer").expect("renamed");
    assert_eq!(files.presets("eq"), ["Cold", "Warmer"]);
}

/// A preset deleted is no longer listed.
pub fn a_deleted_preset_is_gone_from_the_list<F: RigFiles>(new: impl Fn() -> F) {
    let files = new();
    files.save_preset("eq", "Warm", &preset(1.0)).expect("saved");
    files.delete_preset("eq", "Warm").expect("deleted");
    assert!(files.presets("eq").is_empty());
    assert!(files.load_preset("eq", "Warm").is_err());
}

/// A profile edited is the session's: read back whole, and edited again.
pub fn an_edited_profile_is_read_back<D: signal_performance::ProfileDocument>(new: impl Fn(signal_performance::Profile) -> D) {
    // The starter without its captures: blocks every implementation can make.
    let mut starting = signal_performance::worship_bass("/made/up/captures");
    for lane in starting
        .stacks
        .iter_mut()
        .flat_map(|stack| stack.patches.iter_mut())
        .flat_map(|patch| patch.chain.lanes.iter_mut())
    {
        lane.blocks.retain(|block| block.kind != signal::BlockKind::Signal("nam".into()));
    }
    let document = new(starting.clone());
    assert_eq!(document.profile(), Some(starting.clone()));
    let mut edited = starting.clone();
    edited.stacks[0].patches[0].chain.lanes[0].blocks[0].bypass = true;
    document.edit(&edited).expect("edited");
    assert_eq!(document.profile(), Some(edited.clone()));
    let mut again = edited.clone();
    again.stacks[0].name = "Renamed".into();
    document.edit(&again).expect("edited again");
    assert_eq!(document.profile(), Some(again));
}

/// Every promise as a `#[test]` of its own: `suite!(rig, <make one>)` for a
/// [`LiveRig`] (`Fn(&signal::Patches) -> impl LiveRig`), in a module called
/// `rig_conformance`; `suite!(files, <make one>)` for [`RigFiles`]
/// (`Fn() -> impl RigFiles`, each fresh and empty), in `files_conformance`.
#[macro_export]
macro_rules! suite {
    (rig, $new:expr) => {
        /// The live rig's promises (`signal-performance-conformance`), one test each.
        #[allow(unused_imports)]
        mod rig_conformance {
            use super::*;

            #[test]
            fn its_patches_are_the_ones_it_was_given() {
                $crate::its_patches_are_the_ones_it_was_given($new);
            }
            #[test]
            fn a_patch_plays_by_its_id_and_an_unknown_one_is_refused() {
                $crate::a_patch_plays_by_its_id_and_an_unknown_one_is_refused($new);
            }
            #[test]
            fn values_and_bypass_reach_a_named_block_only() {
                $crate::values_and_bypass_reach_a_named_block_only($new);
            }
            #[test]
            fn a_layers_notes_are_set_by_its_name() {
                $crate::a_layers_notes_are_set_by_its_name($new);
            }
            #[test]
            fn a_patch_rebuilt_answers_with_its_new_blocks() {
                $crate::a_patch_rebuilt_answers_with_its_new_blocks($new);
            }
            #[test]
            fn the_tuner_and_the_meter_read_within_bounds() {
                $crate::the_tuner_and_the_meter_read_within_bounds($new);
            }
            #[test]
            fn a_blocks_parameters_are_known() {
                $crate::a_blocks_parameters_are_known($new);
            }
        }
    };
    (document, $new:expr) => {
        /// The session's profile's promises (`signal-performance-conformance`), one test each.
        #[allow(unused_imports)]
        mod document_conformance {
            use super::*;

            #[test]
            fn an_edited_profile_is_read_back() {
                $crate::an_edited_profile_is_read_back($new);
            }
        }
    };
    (files, $new:expr) => {
        /// The rig's files' promises (`signal-performance-conformance`), one test each.
        #[allow(unused_imports)]
        mod files_conformance {
            use super::*;

            #[test]
            fn a_preset_saved_loads_back() {
                $crate::a_preset_saved_loads_back($new);
            }
            #[test]
            fn presets_are_listed_in_order() {
                $crate::presets_are_listed_in_order($new);
            }
            #[test]
            fn a_taken_or_bad_name_is_refused() {
                $crate::a_taken_or_bad_name_is_refused($new);
            }
            #[test]
            fn a_deleted_preset_is_gone_from_the_list() {
                $crate::a_deleted_preset_is_gone_from_the_list($new);
            }
        }
    };
}
