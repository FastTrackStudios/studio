//! The profile as the screen names it: patch ids, the playing patch's
//! blocks, what a block is called.

use signal::{Block, BlockKind};
use signal_performance::Profile;

/// The rig's id for a patch: `stack/patch`.
#[must_use]
pub fn patch_id(stack: &str, patch: &str) -> String {
    signal_performance::patch_id(stack, patch)
}

/// The playing patch's blocks, in order.
#[must_use]
pub fn blocks(profile: &Profile) -> Vec<Block> {
    profile.blocks()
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
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}
