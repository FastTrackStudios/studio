//! Building a patch's chain: its blocks added, moved, copied, replaced and
//! deleted, one [`BlockEdit`] at a time ([`edit_blocks`]). A block's id is
//! what macros, switches and the rig address, so an edit keeps the ids of
//! the blocks it isn't about; a macro lets go of a block that's gone.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use serde::{Deserialize, Serialize};
use signal::{Block, Chain, Layer};

use crate::{guitar::profile, presets::rank};

/// One change to a chain's blocks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "block_edit")]
pub enum BlockEdit {
    /// `block`, just after block `after` (none: first), in the module it
    /// names, else in that block's.
    Add {
        block: Block,
        after: Option<String>,
    },
    /// Block `block` just after block `after` (none: first), in the module
    /// it lands in.
    Move {
        block: String,
        after: Option<String>,
    },
    /// Block `block` where `onto` is; `onto` and what's between them move up
    /// to where it came from. In module `module` from now on (none: the one
    /// it's in).
    Drop {
        block: String,
        onto: String,
        #[serde(default)]
        module: Option<String>,
    },
    /// A copy of `block` just after it: a second drive into the first.
    Stack {
        block: String,
    },
    /// `with` where `block` is, under its id: what it was set to goes, and
    /// what macros moved on it, unless they are of one kind.
    Replace {
        block: String,
        with: Block,
    },
    Delete {
        block: String,
    },
}

/// A block as it was set when it was kept under `name`: `block.id` says
/// which of the patch's it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Variation {
    pub name: String,
    pub block: Block,
}

impl Variation {
    /// `block` is set so now, whether it's bypassed or not.
    #[must_use]
    pub fn is(&self, block: &Block) -> bool {
        self.block
            == Block {
                bypass: self.block.bypass,
                module: self.block.module.clone(),
                phase: self.block.phase,
                face: self.block.face.clone(),
                ..block.clone()
            }
    }
}

/// One change to the variations kept of a patch's blocks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "variation_edit")]
pub enum VariationEdit {
    /// Block `block` as it's set now, kept as `name` (over one so called).
    Keep {
        block: String,
        name: String,
    },
    /// Block `block` set as its variation `name`; bypassed as it was.
    Recall {
        block: String,
        name: String,
    },
    Forget {
        block: String,
        name: String,
    },
}

/// Why an edit of a chain's blocks was refused.
#[derive(Debug, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
pub enum BlockError {
    #[error("no block {0}")]
    NoBlock(String),
    #[error("the patch has no layer")]
    NoLayer,
    #[error("no variation {0:?}")]
    NoVariation(String),
}

/// Does `edit` to `chain`: the id of the block it's about (a deleted one's
/// neighbour, for the screen to pick; none when it was the only one).
///
/// # Errors
///
/// It names a block the chain hasn't ([`BlockError`]); the chain is
/// unchanged.
pub fn edit_blocks(chain: &mut Chain, edit: BlockEdit) -> Result<Option<String>, BlockError> {
    match edit {
        BlockEdit::Add { mut block, after } => {
            let (lane, at) = place(chain, after.as_deref())?;
            block.id = free_id(chain, &block.id);
            let layer = &mut chain.lanes[lane];
            let id = block.id.clone();
            let named = block.module.take();
            join(layer, at, block);
            if named.is_some() {
                layer.blocks[at].module = named;
            }
            crate::macros::connect(chain, &id);
            Ok(Some(id))
        }
        BlockEdit::Move { block, after } => {
            let from = find(chain, &block)?;
            if after.as_deref() == Some(block.as_str()) {
                return Ok(Some(block));
            }
            // Refused before anything moves.
            place(chain, after.as_deref())?;
            let moved = chain.lanes[from.0].blocks.remove(from.1);
            let (lane, to) = place(chain, after.as_deref())?;
            let moved = settle(chain, from.0, lane, moved);
            let id = moved.id.clone();
            join(&mut chain.lanes[lane], to, moved);
            Ok(Some(id))
        }
        BlockEdit::Drop { block, onto, module } => {
            let from = find(chain, &block)?;
            let (lane, to) = find(chain, &onto)?;
            let phase = chain.lanes[lane].blocks[to].phase;
            let moved = chain.lanes[from.0].blocks.remove(from.1);
            let moved = settle(chain, from.0, lane, moved);
            let moved = Block {
                module: module.or(moved.module.clone()),
                phase,
                ..moved
            };
            let id = moved.id.clone();
            // Counted before it was taken out: later in its own layer, it
            // lands after `onto`.
            chain.lanes[lane].blocks.insert(to, moved);
            Ok(Some(id))
        }
        BlockEdit::Stack { block } => {
            let (lane, at) = find(chain, &block)?;
            let mut copy = chain.lanes[lane].blocks[at].clone();
            copy.id = free_id(chain, &copy.id);
            let layer = &mut chain.lanes[lane];
            let id = copy.id.clone();
            layer.blocks.insert(at + 1, copy);
            Ok(Some(id))
        }
        BlockEdit::Replace { block, mut with } => {
            let (lane, at) = find(chain, &block)?;
            let layer = &mut chain.lanes[lane];
            let was = &layer.blocks[at];
            let same_kind = was.kind == with.kind && was.algorithm == with.algorithm;
            with.id.clone_from(&was.id);
            with.module.clone_from(&was.module);
            with.phase = was.phase;
            layer.blocks[at] = with;
            let name = layer.name.clone();
            if !same_kind {
                let_go(chain, &name, &block);
                crate::macros::connect(chain, &block);
            }
            Ok(Some(block))
        }
        BlockEdit::Delete { block } => {
            let (lane, at) = find(chain, &block)?;
            let layer = &mut chain.lanes[lane];
            layer.blocks.remove(at);
            let next = layer.blocks.get(at).or(layer.blocks.last()).map(|block| block.id.clone());
            let name = layer.name.clone();
            let_go(chain, &name, &block);
            Ok(next)
        }
    }
}

/// Does `edit` to the variations of `variations`, kept of `chain`'s blocks:
/// the block it's about.
///
/// # Errors
///
/// It names a block or a variation there isn't; nothing is changed.
pub fn edit_variations(chain: &mut Chain, variations: &mut Vec<Variation>, edit: VariationEdit) -> Result<Option<String>, BlockError> {
    let found =
        |variations: &[Variation], block: &str, name: &str| variations.iter().position(|each| each.block.id == block && each.name == name);
    match edit {
        VariationEdit::Keep { block, name } => {
            let (lane, at) = find(chain, &block)?;
            let kept = Variation {
                name: name.trim().to_string(),
                block: chain.lanes[lane].blocks[at].clone(),
            };
            match found(variations, &block, &kept.name) {
                Some(at) => variations[at] = kept,
                None => variations.push(kept),
            }
            Ok(Some(block))
        }
        VariationEdit::Recall { block, name } => {
            let at = found(variations, &block, &name).ok_or(BlockError::NoVariation(name))?;
            let mut with = variations[at].block.clone();
            let (lane, here) = find(chain, &block)?;
            with.bypass = chain.lanes[lane].blocks[here].bypass;
            edit_blocks(chain, BlockEdit::Replace { block, with })
        }
        VariationEdit::Forget { block, name } => {
            let at = found(variations, &block, &name).ok_or(BlockError::NoVariation(name))?;
            variations.remove(at);
            Ok(Some(block))
        }
    }
}

/// The blocks a rig's slots ([`crate::layout::guitar`]) start with, one of
/// each kind: `(kind, block)`, in the chain's order.
#[must_use]
pub fn starters() -> Vec<(String, Block)> {
    let mut found: Vec<(String, Block)> = Vec::new();
    for slot in crate::layout::guitar().into_iter().flat_map(|module| module.slots) {
        if found.iter().any(|(kind, _)| *kind == slot.kind) {
            continue;
        }
        let name = match slot.kind.as_str() {
            "eq" => "EQ".to_string(),
            "trem" => "Tremolo".to_string(),
            kind => kind
                .chars()
                .enumerate()
                .map(|(at, c)| if at == 0 { c.to_ascii_uppercase() } else { c })
                .collect(),
        };
        let id = slot.blocks.first().map_or(slot.kind.as_str(), String::as_str);
        if let Some(block) = starting(&slot.kind, id, &name) {
            found.push((slot.kind, block));
        }
    }
    found
}

/// What a slot of `kind` ([`crate::layout::Slot`]) starts with, as block
/// `id` called `name`: heard at once and gently, a delay on the tempo at an
/// eighth note. None: a kind that needs a file (a capture's), or that
/// nothing plays.
#[must_use]
pub fn starting(kind: &str, id: &str, name: &str) -> Option<Block> {
    /// The contract's note values: 1/8.
    const EIGHTH: f64 = 9.0;
    let (processor, values): (&str, &[(&str, f64)]) = match kind {
        "compressor" => ("comp", &[("threshold", -24.0), ("ratio", 3.0)]),
        "gate" => ("gate", &[("threshold", -60.0)]),
        "limiter" => ("limiter", &[("in_gain", 0.0)]),
        "eq" | "volume" => ("eq", &[("output_gain", 0.0)]),
        "pitch" => ("pitch", &[("semitones", 12.0), ("algo", profile::PITCH_POLY_OCTAVE), ("mix", 0.4)]),
        "drive" | "boost" => ("saturation", &[("profile", profile::SAT_TRANSISTOR), ("drive", 0.45)]),
        "chorus" => ("modulation", &[("profile", profile::MOD_CE2), ("mix", 0.5)]),
        "flanger" => ("modulation", &[("profile", profile::MOD_FLANGER), ("mix", 0.5)]),
        "vibrato" => ("modulation", &[("profile", profile::MOD_VIBRATO), ("depth", 0.5)]),
        "trem" => ("modulation", &[("profile", profile::MOD_OPTO), ("depth", 0.5)]),
        "delay" => (
            "delay",
            &[
                ("profile", profile::DELAY_DIGITAL),
                ("mix", 0.3),
                ("feedback", 0.35),
                ("link", 1.0),
                ("time_sync", 1.0),
                ("div_l", EIGHTH),
                ("div_r", EIGHTH),
            ],
        ),
        "reverb" => (
            "reverb",
            &[("profile", profile::VERB_PLATE), ("mix", 0.25), ("decay", 0.4), ("width", 1.0)],
        ),
        _ => return None,
    };
    let params = values.iter().map(|(key, value)| ((*key).to_string(), *value)).collect();
    Some(Block {
        name: name.to_string(),
        params,
        ..Block::signal(id, processor)
    })
}

/// The block a new block `id` goes after in `chain`: the one before the
/// first that comes later in a guitar rig's order (a gate put after the amp
/// takes no drive there with it). None: first.
#[must_use]
pub fn comes_after(chain: &Chain, id: &str) -> Option<String> {
    let new = rank(id);
    let blocks = chain.lanes.first().map(|lane| lane.blocks.as_slice()).unwrap_or_default();
    let at = blocks.iter().position(|block| rank(&block.id) > new).unwrap_or(blocks.len());
    at.checked_sub(1).map(|before| blocks[before].id.clone())
}

/// Where block `id` is: its layer and its place there.
fn find(chain: &Chain, id: &str) -> Result<(usize, usize), BlockError> {
    chain
        .lanes
        .iter()
        .enumerate()
        .find_map(|(lane, layer)| Some((lane, layer.blocks.iter().position(|block| block.id == id)?)))
        .ok_or_else(|| BlockError::NoBlock(id.to_string()))
}

/// Where a block put after `after` goes (none: first of the first layer).
fn place(chain: &Chain, after: Option<&str>) -> Result<(usize, usize), BlockError> {
    match after {
        Some(after) => find(chain, after).map(|(lane, at)| (lane, at + 1)),
        None if chain.lanes.is_empty() => Err(BlockError::NoLayer),
        None => Ok((0, 0)),
    }
}

/// `block` in `layer` at `at`, in the module of the one before it (the one
/// after, when it's first).
fn join(layer: &mut Layer, at: usize, mut block: Block) {
    let beside = at
        .checked_sub(1)
        .and_then(|before| layer.blocks.get(before))
        .or(layer.blocks.get(at));
    if let Some(beside) = beside {
        block.module.clone_from(&beside.module);
        block.phase = beside.phase;
    }
    layer.blocks.insert(at, block);
}

/// `moved`, taken out of layer `from`, for layer `to`: under an id free
/// there, the macros that moved it following.
fn settle(chain: &mut Chain, from: usize, to: usize, mut moved: Block) -> Block {
    if from == to {
        return moved;
    }
    let id = free_id(chain, &moved.id);
    let (was, now) = (chain.lanes[from].name.clone(), chain.lanes[to].name.clone());
    for target in chain.macros.iter_mut().flat_map(|knob| &mut knob.targets) {
        if target.lane == was && target.block == moved.id {
            target.lane.clone_from(&now);
            target.block.clone_from(&id);
        }
    }
    moved.id = id;
    moved
}

/// No macro moves block `block` of layer `lane` any more.
fn let_go(chain: &mut Chain, lane: &str, block: &str) {
    for knob in &mut chain.macros {
        knob.targets.retain(|target| target.lane != lane || target.block != block);
    }
}

/// `base` when no block of `chain` has it, else `base-2`, `base-3`…
/// (counting on from a base that ends so). In any layer: a knob's edit names
/// the block alone, and would go to the first of two.
fn free_id(chain: &Chain, base: &str) -> String {
    let taken = |id: &str| chain.lanes.iter().flat_map(|layer| &layer.blocks).any(|block| block.id == id);
    if !taken(base) {
        return base.to_string();
    }
    let stem = match base.rsplit_once('-') {
        Some((stem, number)) if !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()) => stem,
        _ => base,
    };
    (2..).map(|n| format!("{stem}-{n}")).find(|id| !taken(id)).unwrap_or_default()
}

/// The blocks of `chain`, by id, in order.
#[cfg(test)]
fn ids(chain: &Chain) -> alloc::vec::Vec<&str> {
    chain
        .lanes
        .iter()
        .flat_map(|layer| &layer.blocks)
        .map(|block| block.id.as_str())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use signal::{Macro, MacroTarget};

    fn chain() -> Chain {
        let mut chain = Chain::serial("Lead", ["drive-1", "amp", "verb"].map(|id| Block::signal(id, id)).into());
        chain.lanes[0].blocks[1].module = Some("amp".into());
        let lane = chain.lanes[0].name.clone();
        let target = |block: &str| MacroTarget {
            lane: lane.clone(),
            block: block.into(),
            param: "mix".into(),
            mode: signal::MacroMode::default(),
            min: 0.0,
            max: 1.0,
            ..Default::default()
        };
        chain.macros = alloc::vec![Macro {
            name: "Space".into(),
            targets: alloc::vec![target("verb"), target("amp")],
            value: parameters::Normalized::new(0.0),
            ..Default::default()
        }];
        chain
    }

    #[test]
    fn a_block_is_added_after_another_in_its_module() {
        let mut chain = chain();
        let id = edit_blocks(
            &mut chain,
            BlockEdit::Add {
                block: Block::signal("amp", "nam"),
                after: Some("amp".into()),
            },
        )
        .expect("added");
        assert_eq!(id.as_deref(), Some("amp-2"), "an id of its own");
        assert_eq!(ids(&chain), ["drive-1", "amp", "amp-2", "verb"]);
        assert_eq!(chain.lanes[0].blocks[2].module.as_deref(), Some("amp"));
        edit_blocks(
            &mut chain,
            BlockEdit::Add {
                block: Block::signal("comp", "comp"),
                after: None,
            },
        )
        .expect("added");
        assert_eq!(ids(&chain)[0], "comp");
    }

    /// Whatever slot is filled, nothing goes past the limiter.
    #[test]
    fn no_slot_is_filled_after_the_limiter() {
        let mut chain = chain();
        chain.lanes[0].blocks.push(Block::signal("limit", "limiter"));
        for id in crate::layout::guitar()
            .into_iter()
            .flat_map(|module| module.slots)
            .flat_map(|slot| slot.blocks)
        {
            if id != "limit" {
                assert_ne!(comes_after(&chain, &id).as_deref(), Some("limit"), "{id}");
            }
        }
        assert_eq!(comes_after(&chain, "boost-pedal"), None, "before the drives");
        chain.lanes[0].blocks.insert(2, Block::signal("gate", "gate"));
        assert_eq!(
            comes_after(&chain, "drive-3").as_deref(),
            Some("drive-1"),
            "before the amp, wherever the gate is"
        );
    }

    /// A delay taken out and put back is the Delay knob's again.
    #[test]
    fn a_block_put_back_is_its_knobs_again() {
        let mut chain = chain();
        chain.macros.clear();
        let delay = || starting("delay", "delay", "DLY 1").expect("a delay");
        let add = |chain: &mut Chain| {
            let edit = BlockEdit::Add {
                block: delay(),
                after: Some("verb".into()),
            };
            edit_blocks(chain, edit).expect("added");
        };
        let moved = |chain: &Chain| {
            let knob = chain.macros.iter().find(|knob| knob.name == "Delay").expect("the knob");
            knob.targets.iter().filter(|target| target.block == "delay").count()
        };
        add(&mut chain);
        let all = moved(&chain);
        assert!(all > 0, "a patch with no knobs gets them");
        edit_blocks(&mut chain, BlockEdit::Delete { block: "delay".into() }).expect("deleted");
        assert_eq!(moved(&chain), 0);
        add(&mut chain);
        assert_eq!(moved(&chain), all, "once each");
    }

    #[test]
    fn a_new_delay_is_on_the_tempo_at_an_eighth_and_goes_where_a_delay_goes() {
        let delay = starting("delay", "delay", "DLY 1").expect("a delay");
        assert_eq!(
            (delay.params["time_sync"], delay.params["div_l"], delay.params["div_r"]),
            (1.0, 9.0, 9.0)
        );
        let chain = chain();
        assert_eq!(comes_after(&chain, "delay").as_deref(), Some("amp"), "before the reverb");
        assert_eq!(comes_after(&chain, "drive-2").as_deref(), Some("drive-1"));
        assert_eq!(comes_after(&chain, "gate"), None, "first");
        assert_eq!(starting("amp", "amp", "Amp L"), None, "a capture is picked, not made up");
    }

    #[test]
    fn a_block_moves_either_way_and_onto_itself_stays() {
        let mut chain = chain();
        edit_blocks(
            &mut chain,
            BlockEdit::Move {
                block: "drive-1".into(),
                after: Some("verb".into()),
            },
        )
        .expect("moved");
        assert_eq!(ids(&chain), ["amp", "verb", "drive-1"]);
        edit_blocks(
            &mut chain,
            BlockEdit::Move {
                block: "drive-1".into(),
                after: None,
            },
        )
        .expect("moved");
        assert_eq!(ids(&chain), ["drive-1", "amp", "verb"]);
        edit_blocks(
            &mut chain,
            BlockEdit::Move {
                block: "amp".into(),
                after: Some("amp".into()),
            },
        )
        .expect("stays");
        assert_eq!(ids(&chain), ["drive-1", "amp", "verb"]);
    }

    #[test]
    fn a_block_dropped_on_another_takes_its_place_and_goes_into_a_module() {
        let drop = |block: &str, onto: &str, module: Option<&str>| {
            let mut chain = chain();
            let edit = BlockEdit::Drop {
                block: block.into(),
                onto: onto.into(),
                module: module.map(Into::into),
            };
            assert_eq!(edit_blocks(&mut chain, edit), Ok(Some(block.into())));
            chain
        };
        let back = drop("verb", "amp", Some("Amp"));
        assert_eq!(ids(&back), ["drive-1", "verb", "amp"]);
        assert_eq!(back.lanes[0].blocks[1].module.as_deref(), Some("Amp"));
        let on = drop("amp", "verb", None);
        assert_eq!(ids(&on), ["drive-1", "verb", "amp"]);
        assert_eq!(on.lanes[0].blocks[2].module.as_deref(), Some("amp"), "the one it was in");
        assert_eq!(ids(&drop("drive-1", "verb", None)), ["amp", "verb", "drive-1"]);
        assert_eq!(ids(&drop("amp", "amp", None)), ["drive-1", "amp", "verb"], "onto itself it stays");
    }

    #[test]
    fn a_stacked_copy_counts_on() {
        let mut chain = chain();
        assert_eq!(
            edit_blocks(&mut chain, BlockEdit::Stack { block: "drive-1".into() }),
            Ok(Some("drive-2".into()))
        );
        assert_eq!(ids(&chain), ["drive-1", "drive-2", "amp", "verb"]);
    }

    #[test]
    fn a_replaced_block_keeps_its_place_and_macros_only_of_its_kind() {
        let mut chain = chain();
        edit_blocks(
            &mut chain,
            BlockEdit::Replace {
                block: "verb".into(),
                with: Block::signal("x", "verb"),
            },
        )
        .expect("replaced");
        assert_eq!(chain.macros[0].targets.len(), 2, "one of its kind keeps its macros");
        edit_blocks(
            &mut chain,
            BlockEdit::Replace {
                block: "verb".into(),
                with: Block::signal("x", "delay"),
            },
        )
        .expect("replaced");
        assert_eq!(ids(&chain), ["drive-1", "amp", "verb"]);
        assert_eq!(chain.macros[0].targets.len(), 1);
    }

    #[test]
    fn a_blocks_variation_is_kept_recalled_and_forgotten() {
        let (mut chain, mut kept) = (chain(), Vec::new());
        let mix = |chain: &mut Chain, to: f64| {
            chain.lanes[0].blocks[2].params.insert("mix".into(), to);
        };
        let named = |name: &str| (String::from("verb"), String::from(name));
        let mut edit = |chain: &mut Chain, edit| {
            edit_variations(chain, &mut kept, edit).map(|_| {
                kept.iter()
                    .map(|each| (each.name.clone(), each.is(&chain.lanes[0].blocks[2])))
                    .collect::<Vec<_>>()
            })
        };
        mix(&mut chain, 0.2);
        let (block, name) = named(" Small ");
        assert_eq!(
            edit(&mut chain, VariationEdit::Keep { block, name }),
            Ok(alloc::vec![("Small".into(), true)])
        );
        mix(&mut chain, 0.7);
        chain.lanes[0].blocks[2].bypass = true;
        let (block, name) = named("Small");
        assert_eq!(
            edit(&mut chain, VariationEdit::Recall { block, name }),
            Ok(alloc::vec![("Small".into(), true)])
        );
        assert_eq!(chain.lanes[0].blocks[2].params["mix"], 0.2);
        assert!(chain.lanes[0].blocks[2].bypass, "still bypassed");
        assert_eq!(chain.macros[0].targets.len(), 2, "its macros stay");
        let (block, name) = named("Large");
        assert_eq!(
            edit(&mut chain, VariationEdit::Recall { block, name }),
            Err(BlockError::NoVariation("Large".into()))
        );
        let (block, name) = named("Small");
        assert_eq!(edit(&mut chain, VariationEdit::Forget { block, name }), Ok(alloc::vec![]));
    }

    #[test]
    fn a_new_block_can_be_of_each_kind_that_needs_no_file() {
        let kinds: Vec<String> = starters().into_iter().map(|(kind, _)| kind).collect();
        for kind in ["compressor", "drive", "eq", "chorus", "delay", "reverb"] {
            assert_eq!(kinds.iter().filter(|each| *each == kind).count(), 1, "{kind} once in {kinds:?}");
        }
    }

    #[test]
    fn a_deleted_block_leaves_its_macros_and_picks_a_neighbour() {
        let mut chain = chain();
        assert_eq!(
            edit_blocks(&mut chain, BlockEdit::Delete { block: "verb".into() }),
            Ok(Some("amp".into()))
        );
        assert_eq!(chain.macros[0].targets.len(), 1);
    }

    #[test]
    fn a_block_that_isnt_there_is_refused_and_nothing_changes() {
        let mut chain = chain();
        let before = chain.clone();
        for edit in [
            BlockEdit::Move {
                block: "amp".into(),
                after: Some("gone".into()),
            },
            BlockEdit::Move {
                block: "gone".into(),
                after: None,
            },
            BlockEdit::Drop {
                block: "amp".into(),
                onto: "gone".into(),
                module: None,
            },
            BlockEdit::Drop {
                block: "gone".into(),
                onto: "amp".into(),
                module: None,
            },
            BlockEdit::Stack { block: "gone".into() },
            BlockEdit::Delete { block: "gone".into() },
        ] {
            assert_eq!(edit_blocks(&mut chain, edit), Err(BlockError::NoBlock("gone".into())));
        }
        assert_eq!(chain, before);
    }

    /// A knob's edit names a block alone: no two of a patch share an id,
    /// whichever layers they're in.
    #[test]
    fn a_new_block_has_an_id_no_layer_has() {
        let mut chain = chain();
        let mut other = chain.lanes[0].clone();
        other.name = "Time".into();
        other.blocks = alloc::vec![Block::signal("delay", "delay")];
        chain.lanes.push(other);
        let add = BlockEdit::Add {
            block: Block::signal("delay", "delay"),
            after: Some("amp".into()),
        };
        assert_eq!(edit_blocks(&mut chain, add), Ok(Some("delay-2".into())));
        let stack = BlockEdit::Stack { block: "delay".into() };
        assert_eq!(edit_blocks(&mut chain, stack), Ok(Some("delay-3".into())));
    }
}
