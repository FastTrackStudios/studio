//! An edit made on one screen of a patch another screen has edited since.

use signal::{Block, Chain, Layer};
use signal_performance::{Profile, Stack, patch_id};

fn find<'a>(chain: &'a Chain, id: &str) -> Option<&'a Block> {
    chain.lanes.iter().flat_map(|lane| &lane.blocks).find(|block| block.id == id)
}

/// `mine` with what was changed from `was` to `now` and nothing else: a
/// value turned on this side meanwhile stays, unless the same was turned.
#[must_use]
pub fn merged(mine: &Chain, was: &Chain, now: &Chain) -> Chain {
    // The same blocks in the same places, and all but them as it was: only
    // blocks changed, and this side's chain stays the one they're in.
    let mut bare = now.clone();
    for block in bare.lanes.iter_mut().flat_map(|lane| &mut lane.blocks) {
        if let Some(was) = find(was, &block.id) {
            block.clone_from(was);
        }
    }
    // A macro turned is no more than that, too.
    for each in &mut bare.macros {
        if let Some(was) = was.macros.iter().find(|was| was.name == each.name) {
            each.value = was.value;
        }
    }
    let mut chain = if bare == *was {
        mine.clone()
    } else if emptied(&bare) == emptied(was) && mine.lanes.len() == was.lanes.len() {
        // Blocks put in, taken out or moved: so were some here, perhaps.
        let mut chain = mine.clone();
        for ((lane, was), now) in chain.lanes.iter_mut().zip(&was.lanes).zip(&now.lanes) {
            lane.blocks = merged_blocks(&lane.blocks, &was.blocks, &now.blocks);
        }
        chain
    } else {
        now.clone()
    };
    for each in &mut chain.macros {
        let value_in = |chain: &Chain| chain.macros.iter().find(|other| other.name == each.name).map(|other| other.value);
        if let (Some(mine), Some(was), Some(now)) = (value_in(mine), value_in(was), value_in(now)) {
            each.value = if now == was { mine } else { now };
        }
    }
    for block in chain.lanes.iter_mut().flat_map(|lane| &mut lane.blocks) {
        if let (Some(mine), Some(was), Some(now)) = (find(mine, &block.id), find(was, &block.id), find(now, &block.id)) {
            *block = merged_block(mine, was, now);
        }
    }
    chain
}

/// `chain` with no blocks in it: how it's laid out.
fn emptied(chain: &Chain) -> Chain {
    let mut chain = chain.clone();
    chain.lanes.iter_mut().for_each(|lane: &mut Layer| lane.blocks.clear());
    chain
}

/// `mine` with the blocks put in and taken out from `was` to `now`; moved
/// there, in that order.
fn merged_blocks(mine: &[Block], was: &[Block], now: &[Block]) -> Vec<Block> {
    let has = |list: &[Block], id: &str| list.iter().any(|block| block.id == id);
    let both = |list: &[Block], other: &[Block]| -> Vec<String> {
        let ids = list.iter().map(|block| block.id.clone());
        ids.filter(|id| has(other, id)).collect()
    };
    // The side that moved some has the order; the other's new ones go in
    // after the block they follow there.
    let (order, other) = if both(was, now) == both(now, was) {
        (mine, now)
    } else {
        (now, mine)
    };
    let mut merged: Vec<Block> = order
        .iter()
        .filter(|block| has(other, &block.id) || !has(was, &block.id))
        .cloned()
        .collect();
    for (at, block) in other.iter().enumerate() {
        if has(was, &block.id) || has(&merged, &block.id) {
            continue;
        }
        let after = other[..at]
            .iter()
            .rev()
            .find_map(|before| merged.iter().position(|each| each.id == before.id));
        merged.insert(after.map_or(0, |after| after + 1), block.clone());
    }
    merged
}

/// `mine` with what was changed of the profile from `was` to `now`: its
/// patches' chains as [`merged`], and its stacks, patches, switches and
/// layout when they were changed there.
#[must_use]
pub fn merged_profile(mine: &Profile, was: &Profile, now: &Profile) -> Profile {
    let bare = |profile: &Profile| {
        let mut bare = profile.clone();
        for patch in bare.stacks.iter_mut().flat_map(|stack| &mut stack.patches) {
            patch.chain = Chain::default();
        }
        bare.playing = was.playing.clone();
        bare.stacks.iter_mut().for_each(|stack: &mut Stack| stack.playing_patch = 0);
        bare
    };
    let chain_in = |profile: &Profile, id: &str| {
        profile.stacks.iter().find_map(|stack| {
            let patch = stack.patches.iter().find(|patch| patch_id(&stack.id.0, &patch.id.0) == id)?;
            Some(patch.chain.clone())
        })
    };
    let mut profile = if bare(now) == bare(was) { mine.clone() } else { now.clone() };
    // A stack or a patch made here since is kept.
    for stack in &mine.stacks {
        let before = was.stacks.iter().find(|each| each.id == stack.id);
        match (profile.stacks.iter_mut().find(|each| each.id == stack.id), before) {
            (Some(there), _) => {
                let made = stack.patches.iter().filter(|patch| {
                    let known = |each: &signal_performance::Patch| each.id == patch.id;
                    !before.is_some_and(|before| before.patches.iter().any(known)) && !there.patches.iter().any(known)
                });
                let made: Vec<_> = made.cloned().collect();
                there.patches.extend(made);
            }
            (None, None) => profile.stacks.push(stack.clone()),
            (None, Some(_)) => {}
        }
    }
    // What plays is the rig's own, as long as it's still there.
    if chain_in(&profile, &mine.playing_id()).is_some() {
        profile.playing = mine.playing.clone();
    }
    profile.name.clone_from(&mine.name);
    for stack in &mut profile.stacks {
        for patch in &mut stack.patches {
            let id = patch_id(&stack.id.0, &patch.id.0);
            if let (Some(mine), Some(was), Some(now)) = (chain_in(mine, &id), chain_in(was, &id), chain_in(now, &id)) {
                patch.chain = merged(&mine, &was, &now);
            }
        }
    }
    profile
}

fn merged_block(mine: &Block, was: &Block, now: &Block) -> Block {
    let mut rest = now.clone();
    rest.params.clone_from(&was.params);
    rest.bypass = was.bypass;
    if rest != *was {
        // Another effect, face or file: its values go with it.
        return now.clone();
    }
    let mut block = mine.clone();
    if now.bypass != was.bypass {
        block.bypass = now.bypass;
    }
    for (key, value) in &now.params {
        if was.params.get(key) != Some(value) {
            block.params.insert(key.clone(), *value);
        }
    }
    for key in was.params.keys().filter(|key| !now.params.contains_key(*key)) {
        block.params.remove(key);
    }
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain(mix: f64, feedback: f64) -> Chain {
        let mut delay = Block::signal("delay", "delay");
        delay.params.insert("mix".into(), mix);
        delay.params.insert("feedback".into(), feedback);
        Chain::serial("a", vec![Block::signal("eq", "eq"), delay])
    }

    /// A macro turned on the phone, a block added and another macro turned on
    /// the device since: all three are kept.
    #[test]
    fn a_macro_turned_leaves_the_other_sides_blocks_and_macros() {
        let knob = |name: &str, value: f64| signal::Macro {
            name: name.into(),
            targets: Vec::new(),
            value: parameters::Normalized::new(value),
        };
        let with = |reverb: f64, delay: f64| Chain {
            macros: vec![knob("Reverb", reverb), knob("Delay", delay)],
            ..chain(0.3, 0.2)
        };
        let mut mine = with(0.1, 0.9);
        mine.lanes[0].blocks.push(Block::signal("mod", "modulation"));
        let kept = merged(&mine, &with(0.1, 0.2), &with(0.7, 0.2));
        assert_eq!(kept.lanes[0].blocks.len(), 3, "the block added there");
        assert_eq!(kept.macros, with(0.7, 0.9).macros);
    }

    /// The device turned the mix and the phone, which hasn't heard of it,
    /// the feedback, then a block added: both are kept.
    #[test]
    fn both_sides_edits_are_kept() {
        let was = chain(0.3, 0.2);
        let mine = chain(0.6, 0.2);
        assert_eq!(merged(&mine, &was, &chain(0.3, 0.5)), chain(0.6, 0.5));
        assert_eq!(merged(&mine, &was, &chain(0.4, 0.2)), chain(0.4, 0.2), "the last of two wins");

        let mut added = was.clone();
        added.lanes[0].blocks.push(Block::signal("mod", "modulation"));
        let kept = merged(&mine, &was, &added);
        assert_eq!(kept.lanes[0].blocks.len(), 3);
        assert_eq!(kept.lanes[0].blocks[1].params["mix"], 0.6);

        let mut off = was.clone();
        off.lanes[0].blocks[0].bypass = true;
        assert!(merged(&mine, &was, &off).lanes[0].blocks[0].bypass);
        assert_eq!(merged(&added, &was, &off).lanes[0].blocks.len(), 3, "a block added here stays");
    }

    fn ids(chain: &Chain) -> Vec<&str> {
        chain.lanes[0].blocks.iter().map(|block| block.id.as_str()).collect()
    }

    /// Each side put a block in, or took one out, without having heard of
    /// the other's: both are done.
    #[test]
    fn a_block_put_in_on_each_side_and_one_taken_out_are_all_kept() {
        let was = chain(0.3, 0.2);
        let mut mine = was.clone();
        mine.lanes[0].blocks.insert(1, Block::signal("drive", "saturation"));
        let mut now = was.clone();
        now.lanes[0].blocks.push(Block::signal("verb", "reverb"));
        assert_eq!(ids(&merged(&mine, &was, &now)), ["eq", "drive", "delay", "verb"]);
        now.lanes[0].blocks.remove(0);
        assert_eq!(ids(&merged(&mine, &was, &now)), ["drive", "delay", "verb"]);
        now = was.clone();
        now.lanes[0].blocks.reverse();
        assert_eq!(
            ids(&merged(&mine, &was, &now)),
            ["delay", "eq", "drive"],
            "moved there, one put in here"
        );
        mine.lanes[0].blocks.remove(0);
        assert_eq!(ids(&merged(&mine, &was, &now)), ["delay", "drive"], "taken out here");
    }

    /// A patch made on the phone while a knob was turned at the device.
    #[test]
    fn a_patch_made_there_joins_the_knob_turned_here() {
        let was = signal_performance::worship_guitar("/made/up");
        let mut mine = was.clone();
        mine.stacks[0].patches[0].chain.name = "turned here".into();
        let mut now = was.clone();
        let mut made = was.stacks[0].patches[0].clone();
        made.id = signal_performance::PatchId("made".into());
        now.stacks[0].patches.push(made);
        let kept = merged_profile(&mine, &was, &now);
        assert_eq!(kept.stacks[0].patches.len(), was.stacks[0].patches.len() + 1);
        assert_eq!(kept.stacks[0].patches[0].chain.name, "turned here");
        let mut second = now.clone();
        let mut other = was.stacks[0].patches[0].clone();
        other.id = signal_performance::PatchId("other".into());
        second.stacks[0].patches[..].last_mut().expect("the one made").clone_from(&other);
        let both = merged_profile(&kept, &was, &second);
        assert_eq!(
            both.stacks[0].patches.len(),
            was.stacks[0].patches.len() + 2,
            "one made on each of two phones"
        );
        assert_eq!(merged_profile(&mine, &was, &was), mine, "nothing changed there");
    }
}
