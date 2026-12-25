//! An edit made on one screen of a patch another screen has edited since.

use signal::{Block, Chain};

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
    let mut chain = if bare == *was { mine.clone() } else { now.clone() };
    for block in chain.lanes.iter_mut().flat_map(|lane| &mut lane.blocks) {
        if let (Some(mine), Some(was), Some(now)) = (find(mine, &block.id), find(was, &block.id), find(now, &block.id)) {
            *block = merged_block(mine, was, now);
        }
    }
    chain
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
}
