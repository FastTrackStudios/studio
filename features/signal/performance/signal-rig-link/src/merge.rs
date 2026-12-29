//! An edit made on one screen of a patch another screen has edited since.

use signal::{Block, Chain, Macro, MacroTarget};
use signal_performance::{Patch, Playing, Profile, Stack};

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
    // A macro turned is no more than that, too: its place, and where its
    // targets have their middles.
    for each in &mut bare.macros {
        if let Some(was) = was.macros.iter().find(|was| was.name == each.name && moves_the_same(was, each)) {
            each.value = was.value;
            each.targets.clone_from(&was.targets);
        }
    }
    bare.macro_set.clone_from(&was.macro_set);
    let mut chain = if bare == *was {
        mine.clone()
    } else if emptied(&bare) == emptied(was) && mine.lanes.len() == was.lanes.len() {
        // Blocks put in, taken out or moved: so were some here, perhaps.
        let mut chain = mine.clone();
        for ((lane, was), now) in chain.lanes.iter_mut().zip(&was.lanes).zip(&now.lanes) {
            lane.blocks = merged_list(&lane.blocks, &was.blocks, &now.blocks, |block| &block.id);
        }
        chain.macros = merged_macros(&mine.macros, &was.macros, &now.macros);
        chain
    } else {
        now.clone()
    };
    for each in &mut chain.macros {
        let in_it = |chain: &Chain| chain.macros.iter().find(|other| other.name == each.name).cloned();
        if let (Some(mine), Some(was), Some(now)) = (in_it(mine), in_it(was), in_it(now)) {
            each.value = turned(&mine.value, &was.value, &now.value);
            for target in &mut each.targets {
                let of = |knob: &Macro| knob.targets.iter().find(|other| other.moves_the_same(target)).cloned();
                if let (Some(mine), Some(was), Some(now)) = (of(&mine), of(&was), of(&now)) {
                    *target = turned(&mine, &was, &now);
                }
            }
        }
    }
    chain.macro_set = turned(&mine.macro_set, &was.macro_set, &now.macro_set);
    for block in chain.lanes.iter_mut().flat_map(|lane| &mut lane.blocks) {
        if let (Some(mine), Some(was), Some(now)) = (find(mine, &block.id), find(was, &block.id), find(now, &block.id)) {
            *block = merged_block(mine, was, now);
        }
    }
    chain
}

/// Whether both knobs move the same parameters, however far.
fn moves_the_same(one: &Macro, other: &Macro) -> bool {
    one.targets.len() == other.targets.len() && one.targets.iter().zip(&other.targets).all(|(one, other)| one.moves_the_same(other))
}

/// `chain` with no blocks or knobs in it: how it's laid out.
fn emptied(chain: &Chain) -> Chain {
    let mut chain = chain.clone();
    chain.macros.clear();
    chain.lanes.iter_mut().for_each(|lane| lane.blocks.clear());
    chain
}

/// `mine` with the things put in and taken out from `was` to `now`; moved
/// there, in that order. `id` names one.
fn merged_list<T: Clone, K: PartialEq>(mine: &[T], was: &[T], now: &[T], id: impl Fn(&T) -> &K) -> Vec<T> {
    let has = |list: &[T], one: &T| list.iter().any(|each| id(each) == id(one));
    let both = |list: &[T], other: &[T]| list.iter().filter(|each| has(other, each)).cloned().collect::<Vec<T>>();
    // The side that moved some has the order; the other's new ones go in
    // after the one they follow there.
    let (before, after) = (both(was, now), both(now, was));
    let unmoved = before.iter().zip(&after).all(|(before, after)| id(before) == id(after));
    let (order, other) = if unmoved { (mine, now) } else { (now, mine) };
    let mut merged: Vec<T> = order.iter().filter(|each| has(other, each) || !has(was, each)).cloned().collect();
    for (at, one) in other.iter().enumerate() {
        if has(was, one) || has(&merged, one) {
            continue;
        }
        let after = other[..at]
            .iter()
            .rev()
            .find_map(|before| merged.iter().position(|each| id(each) == id(before)));
        merged.insert(after.map_or(0, |after| after + 1), one.clone());
    }
    merged
}

/// `now` where it was changed from `was`, else `mine`.
fn turned<T: Clone + PartialEq>(mine: &T, was: &T, now: &T) -> T {
    if now == was { mine } else { now }.clone()
}

/// `mine`'s knobs with those made, deleted and given targets from `was` to
/// `now` (a block put in joins one); their values are the caller's.
fn merged_macros(mine: &[Macro], was: &[Macro], now: &[Macro]) -> Vec<Macro> {
    let mut knobs = merged_list(mine, was, now, |knob| &knob.name);
    for knob in &mut knobs {
        let of = |list: &[Macro]| list.iter().find(|each| each.name == knob.name).map(|each| each.targets.clone());
        if let (Some(was), Some(now)) = (of(was), of(now)) {
            let has = |list: &[MacroTarget], target: &MacroTarget| list.iter().any(|other| other.moves_the_same(target));
            knob.targets.retain(|target| has(&now, target) || !has(&was, target));
            let joined = now.iter().filter(|target| !has(&was, target)).cloned();
            for target in joined {
                if !has(&knob.targets, &target) {
                    knob.targets.push(target);
                }
            }
        }
    }
    knobs
}

/// `mine` with what was changed of the profile from `was` to `now`: each
/// stack, patch, switch bank and layout changed there, and the patches'
/// chains as [`merged`]; what was changed here meanwhile stays.
#[must_use]
pub fn merged_profile(mine: &Profile, was: &Profile, now: &Profile) -> Profile {
    let mut stacks = merged_list(&mine.stacks, &was.stacks, &now.stacks, |stack| &stack.id);
    for stack in &mut stacks {
        let of = |profile: &Profile| profile.stacks.iter().find(|each| each.id == stack.id).cloned();
        if let (Some(mine), Some(was), Some(now)) = (of(mine), of(was), of(now)) {
            *stack = merged_stack(&mine, &was, &now);
        }
    }
    let mut profile = Profile {
        name: mine.name.clone(),
        stacks,
        switches: turned(&mine.switches, &was.switches, &now.switches),
        playing: mine.playing.clone(),
        tempo_bpm: turned(&mine.tempo_bpm, &was.tempo_bpm, &now.tempo_bpm),
        layout: turned(&mine.layout, &was.layout, &now.layout),
    };
    let plays = |profile: &Profile, playing: &Playing| {
        let stack = profile.stacks.iter().find(|stack| stack.id == playing.stack);
        stack.is_some_and(|stack| stack.patches.iter().any(|patch| patch.id == playing.patch))
    };
    // Deleted there: what plays there now.
    if !plays(&profile, &mine.playing) && plays(&profile, &now.playing) {
        profile.playing = now.playing.clone();
    }
    profile
}

fn merged_stack(mine: &Stack, was: &Stack, now: &Stack) -> Stack {
    let mut patches = merged_list(&mine.patches, &was.patches, &now.patches, |patch| &patch.id);
    for patch in &mut patches {
        let of = |stack: &Stack| stack.patches.iter().find(|each| each.id == patch.id).cloned();
        if let (Some(mine), Some(was), Some(now)) = (of(mine), of(was), of(now)) {
            *patch = Patch {
                id: mine.id.clone(),
                name: turned(&mine.name, &was.name, &now.name),
                chain: merged(&mine.chain, &was.chain, &now.chain),
                modules: turned(&mine.modules, &was.modules, &now.modules),
                variations: turned(&mine.variations, &was.variations, &now.variations),
            };
        }
    }
    // The same patch, wherever it is now.
    let playing = mine.patches.get(mine.playing_patch).map(|patch| &patch.id);
    let playing_patch = patches.iter().position(|patch| Some(&patch.id) == playing).unwrap_or(0);
    Stack {
        id: mine.id.clone(),
        name: turned(&mine.name, &was.name, &now.name),
        colour: turned(&mine.colour, &was.colour, &now.colour),
        patches,
        playing_patch,
    }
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
            ..Default::default()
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
        assert_eq!(ids(&merged(&mine, &was, &now)), ["drive", "delay"], "taken out here");
    }

    /// A block put in joins a knob: still only a block put in, and the knob
    /// has it.
    #[test]
    fn a_block_put_in_that_joins_a_knob_leaves_the_other_sides() {
        let target = |block: &str| signal::MacroTarget {
            lane: "a".into(),
            block: block.into(),
            param: "mix".into(),
            mode: signal::MacroMode::default(),
            min: 0.0,
            max: 1.0,
            ..Default::default()
        };
        let knob = |targets: Vec<signal::MacroTarget>| signal::Macro {
            name: "Delay".into(),
            targets,
            value: parameters::Normalized::new(0.5),
            ..Default::default()
        };
        let mut was = chain(0.3, 0.2);
        was.macros = vec![knob(vec![target("delay")])];
        let mut mine = was.clone();
        mine.lanes[0].blocks.push(Block::signal("chorus", "modulation"));
        let mut now = was.clone();
        now.lanes[0].blocks.push(Block::signal("echo", "delay"));
        now.macros = vec![knob(vec![target("delay"), target("echo")])];
        let kept = merged(&mine, &was, &now);
        assert_eq!(ids(&kept).len(), 4, "{:?}", ids(&kept));
        assert_eq!(kept.macros, now.macros);
    }

    /// A knob turned on one screen, and what it moves set by hand on the
    /// other: it is where it was turned to, and starts from what was set.
    #[test]
    fn a_macro_turned_here_keeps_the_middle_set_there() {
        let knob = |value: f64, middle: f64| signal::Macro {
            name: "Space".into(),
            value: parameters::Normalized::new(value),
            targets: vec![signal::MacroTarget {
                lane: "a".into(),
                block: "reverb".into(),
                param: "mix".into(),
                middle: Some(signal::Middle {
                    knob: parameters::Normalized::new(0.5),
                    value: middle,
                }),
                ..Default::default()
            }],
            ..Default::default()
        };
        let with = |reverb: f64, knob: signal::Macro| Chain {
            macros: vec![knob],
            ..chain(reverb, 0.2)
        };
        let was = with(0.3, knob(0.5, 0.3));
        let mine = with(0.4, knob(0.8, 0.3));
        let now = with(0.35, knob(0.5, 0.35));
        assert_eq!(merged(&mine, &was, &now).macros, [knob(0.8, 0.35)]);
        assert_eq!(merged(&now, &was, &mine).macros, [knob(0.8, 0.35)], "the other way round");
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
        // Renamed, given another switch and one deleted, all here.
        mine.stacks[1].name = "Named here".into();
        mine.switches.main.swap(0, 1);
        let gone = mine.stacks[2].patches.pop().expect("a patch");
        let kept = merged_profile(&mine, &was, &now);
        assert_eq!((&kept.stacks[1].name, &kept.switches), (&mine.stacks[1].name, &mine.switches));
        assert!(kept.stacks[2].patches.iter().all(|patch| patch.id != gone.id));
    }
}
