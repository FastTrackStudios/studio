//! The profile as the engine's rig: patch ids, the playing patch's blocks.

use signal::{Block, BlockKind};
use signal_performance::{Patch, Profile};
use studio_engine::rig::Patches;

/// The rig's id for a patch: `stack/patch`.
#[must_use]
pub fn patch_id(stack: &str, patch: &str) -> String {
    format!("{stack}/{patch}")
}

/// The rig's id for the playing patch.
#[must_use]
pub fn playing_id(profile: &Profile) -> String {
    patch_id(&profile.playing.stack.0, &profile.playing.patch.0)
}

/// Every stack's every patch, and the one playing.
#[must_use]
pub fn patches(profile: &Profile) -> Patches {
    Patches {
        patches: profile
            .stacks
            .iter()
            .flat_map(|stack| stack.patches.iter().map(|patch| (patch_id(&stack.id.0, &patch.id.0), patch.chain.clone())))
            .collect(),
        playing: playing_id(profile),
    }
}

/// The playing patch, to change.
pub fn playing_patch_mut(profile: &mut Profile) -> Option<&mut Patch> {
    let playing = profile.playing.clone();
    profile
        .stacks
        .iter_mut()
        .find(|stack| stack.id == playing.stack)?
        .patches
        .iter_mut()
        .find(|patch| patch.id == playing.patch)
}

/// The playing patch's block `id`, to change.
pub fn block_mut<'a>(profile: &'a mut Profile, id: &str) -> Option<&'a mut Block> {
    playing_patch_mut(profile)?.chain.lanes.iter_mut().flat_map(|lane| lane.blocks.iter_mut()).find(|block| block.id == id)
}

/// The playing patch's blocks, in order.
#[must_use]
pub fn blocks(profile: &Profile) -> Vec<Block> {
    profile.playing_patch().chain.lanes.iter().flat_map(|lane| lane.blocks.iter().cloned()).collect()
}

/// What a block is called on screen.
#[must_use]
pub fn block_name(block: &Block) -> String {
    if !block.name.is_empty() {
        return block.name.clone();
    }
    match &block.kind {
        BlockKind::Signal(kind) => capitalised(kind),
        BlockKind::Plugin(plugin) => plugin.name.clone(),
    }
}

/// What kind of block it is, small.
#[must_use]
pub fn block_kind(block: &Block) -> String {
    match &block.kind {
        BlockKind::Signal(kind) => kind.to_uppercase(),
        BlockKind::Plugin(_) => "PLUG-IN".into(),
    }
}

fn capitalised(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}
