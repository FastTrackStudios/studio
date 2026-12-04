//! The rig's patches, as the engine plays the profile.

use signal_performance::{PerformAction, RIG_BLOCK, RigPatches, patch_id, worship_bass};

fn starter() -> signal_performance::Profile {
    worship_bass("/signal/captures")
}

#[test]
fn every_patch_is_in_the_rig_by_stack_and_patch_and_the_playing_one_is_named() {
    let profile = starter();
    let patches = profile.rig_patches();
    let count: usize = profile.stacks.iter().map(|stack| stack.patches.len()).sum();
    assert_eq!(patches.patches.len(), count);
    assert_eq!(patches.playing, patch_id(&profile.playing.stack.0, &profile.playing.patch.0));
    assert!(patches.patches.iter().any(|(id, _)| *id == patches.playing));
    assert_eq!(patch_id("clean", "one"), "clean/one");
    assert_eq!(RIG_BLOCK, "rig", "the block's name is what saved sessions hold");
}

#[test]
fn a_patch_played_is_the_one_the_rig_plays_first() {
    let mut profile = starter();
    let second = profile.stacks[1].clone();
    profile.apply(PerformAction::PlayStack { stack: second.id.clone() }).expect("a stack of the profile");
    assert_eq!(profile.rig_patches().playing, patch_id(&second.id.0, &second.patches[0].id.0));
    assert_eq!(profile.playing_id(), profile.rig_patches().playing);
}

#[test]
fn the_playing_patchs_blocks_are_found_and_changed_by_id() {
    let mut profile = starter();
    let first = profile.blocks()[0].id.clone();
    profile.block_mut(&first).expect("its first block").bypass = true;
    assert!(profile.blocks()[0].bypass);
    assert!(profile.block_mut("no such block").is_none());
}

#[test]
fn the_patches_keep_their_form_as_the_blocks_state() {
    let patches = RigPatches {
        patches: vec![("a/1".into(), signal::Chain::serial("one", vec![signal::Block::signal("g", "eq")]))],
        playing: "a/1".into(),
    };
    // What the rig block's state holds: a JSON object of the two fields.
    let text = serde_json::to_string(&patches).expect("serializes");
    assert!(text.starts_with("{\"patches\":[[\"a/1\","), "{text}");
    assert_eq!(serde_json::from_str::<RigPatches>(&text).expect("reads back"), patches);
}
