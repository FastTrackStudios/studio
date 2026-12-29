//! Chains saved with a block's old parameter ids, read as they are now.
//!
//! Two of Signal's blocks took their contract's parameters, ids and all:
//!
//! - **`eq`** (on its own face, `parametric`) is the `eq` contract's list
//!   (`freq_3`, the FTS EQ plug-in's ids, in its order). It was the old
//!   engine's table (`band.3.freq`, `gain_scale`, `output`), in that
//!   engine's units. An old block's values are read into the old engine's
//!   state as that engine was given them, then converted as a whole by
//!   `plugin_processors::eq::legacy` (pinned there, id by id): every band's
//!   on (on when it was used and on), and the shape, frequency, gain, Q
//!   and slope of each band the block named, the gain scale and the output
//!   when it named them. The values are written as `f64`, so they reach the
//!   engine as they are and play the old bits (`tests/legacy_eq.rs`). A
//!   band whose slope is still the saved one keeps that engine's curve too
//!   ([`old_curves`]).
//! - **`nam`** is the `nam` contract's: `input_db` and `output_db`, which
//!   were `input` and `output` (same range, same dB).
//!
//! A macro naming an old id is pointed at the new one; a `Set` target's
//! two ends are converted as the values are. A key the block already holds
//! under its new id wins over its old one (a block edited after it was
//! read). An `eq` block on another face (`channel`, `ssl-e`) keeps its
//! controls: only the face's map changed, and it reads the old table
//! itself (`plugin_processors::algorithms`).

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::state::{BlockSpec, MacroMode, Preset};
use signal::BlockKind;

/// Which of Signal's blocks took new ids: the EQ on its own face, the NAM.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Eq,
    Nam,
}

fn kind(block: &BlockSpec) -> Option<Kind> {
    match &block.kind {
        BlockKind::Signal(name) if name == "eq" && matches!(block.algorithm.as_deref(), None | Some("parametric")) => Some(Kind::Eq),
        BlockKind::Signal(name) if name == "nam" => Some(Kind::Nam),
        _ => None,
    }
}

/// Whether `id` says a `kind` block was saved with old ids (the EQ's
/// `gain_scale` is an old id and a new one: it says nothing).
fn only_old(kind: Kind, id: &str) -> bool {
    match kind {
        #[cfg(feature = "fx")]
        Kind::Eq => plugin_processors::eq::legacy::only_old(id),
        _ => renamed(kind, id).is_some(),
    }
}

/// Old id `old` of a `kind` block: its new id, and how a plain value in its
/// old units reads in the new ones.
fn renamed(kind: Kind, old: &str) -> Option<(String, fn(f32) -> f32)> {
    match kind {
        #[cfg(feature = "fx")]
        Kind::Eq => {
            use plugin_processors::eq::legacy;
            let new = legacy::contract_id(old)?;
            let value: fn(f32) -> f32 = match old {
                "gain_scale" => |v| dsp_core::num::narrow(legacy::gain_scale(v)),
                "output" => |v| dsp_core::num::narrow(legacy::output(v)),
                id if id.ends_with(".q") => |v| dsp_core::num::narrow(legacy::q(v)),
                _ => same,
            };
            Some((new, value))
        }
        #[cfg(feature = "nam")]
        Kind::Nam => match old {
            "input" => Some((nam::id::INPUT.into(), same)),
            "output" => Some((nam::id::OUTPUT.into(), same)),
            _ => None,
        },
        #[allow(unreachable_patterns)]
        _ => None,
    }
}

/// Whether block `name` on `algorithm` reads `id` as one of its parameters'
/// old ids ([`upgrade`]).
#[must_use]
pub fn reads(name: &str, algorithm: Option<&str>, id: &str) -> bool {
    let mut block = BlockSpec::signal("", name);
    block.algorithm = algorithm.map(ToString::to_string);
    kind(&block).is_some_and(|kind| only_old(kind, id))
}

fn same(value: f32) -> f32 {
    value
}

/// `preset` with every block saved under old ids read into the new ones,
/// and every macro naming one pointed at it. A preset with none comes back
/// equal.
#[must_use]
pub fn upgrade(preset: &Preset) -> Preset {
    let mut preset = preset.clone();
    let mut old_blocks: Vec<(String, String, Kind)> = Vec::new();
    for at in 0..preset.lanes.len() {
        for b in 0..preset.lanes[at].blocks.len() {
            let forced = named_old(&preset, &preset.lanes[at].name, &preset.lanes[at].blocks[b]);
            let lane = &mut preset.lanes[at];
            if let Some(kind) = upgrade_block(&mut lane.blocks[b], forced) {
                old_blocks.push((lane.name.clone(), lane.blocks[b].id.clone(), kind));
            }
        }
    }
    for target in preset.macros.iter_mut().flat_map(|m| m.targets.iter_mut()) {
        let kind = old_blocks
            .iter()
            .find(|(lane, block, _)| *lane == target.lane && *block == target.block)
            .map(|(_, _, kind)| *kind);
        if let Some((new, value)) = kind.and_then(|kind| renamed(kind, &target.param)) {
            target.param = new;
            if target.mode == MacroMode::Set {
                target.min = value(target.min);
                target.max = value(target.max);
            }
        }
    }
    preset
}

/// Whether a macro names `block` by an old id: that says it is old, even one
/// that holds no value of its own (every value at the old defaults).
fn named_old(preset: &Preset, lane: &str, block: &BlockSpec) -> bool {
    let kind = kind(block);
    preset
        .macros
        .iter()
        .flat_map(|m| &m.targets)
        .any(|t| t.lane == lane && t.block == block.id && kind.is_some_and(|kind| only_old(kind, &t.param)))
}

/// Which bands (the first is bit 0) of `lane`'s EQ block `id` keep the
/// curves of the engine they were saved with, as `saved` was before
/// [`upgrade`]: all of an old block's, but those whose slope was set since,
/// under its new id.
///
/// A cut between two whole slopes and a Flat Tilt off 48 kHz are designed
/// anew since #2469, up to 5 dB from what they were. A song doesn't change by
/// itself.
#[must_use]
pub(crate) fn old_curves(saved: &Preset, lane: &str, id: &str) -> u32 {
    #[cfg(feature = "fx")]
    {
        let block = saved
            .lanes
            .iter()
            .filter(|l| l.name == lane)
            .flat_map(|l| &l.blocks)
            .find(|block| block.id == id);
        let Some(block) = block else { return 0 };
        let named = named_old(saved, lane, block);
        core::iter::successors(Some(block), |block| block.fallback.as_deref())
            .filter(|block| kind(block) == Some(Kind::Eq))
            .find(|block| named || block.params.keys().any(|key| only_old(Kind::Eq, key)))
            .map_or(0, |block| {
                (0..plugin_processors::eq::BANDS)
                    .filter(|band| !block.params.contains_key(&eq_slope(*band)))
                    .fold(0, |bands, band| bands | 1 << band)
            })
    }
    #[cfg(not(feature = "fx"))]
    {
        let _ = (saved, lane, id);
        0
    }
}

/// Band `band`'s slope, by its new id.
#[cfg(feature = "fx")]
fn eq_slope(band: usize) -> String {
    plugin_processors::eq::legacy::contract_id(&alloc::format!("band.{}.slope", band + 1)).unwrap_or_default()
}

/// `block`, written with old ids, read into the new ones: how a block
/// voiced on the old engine is written now (the kit's band-pass).
#[must_use]
pub fn read_old(mut block: BlockSpec) -> BlockSpec {
    upgrade_block(&mut block, false);
    block
}

/// `block` (and its fallback) read into its new ids, when it holds an old
/// one or `forced`: which kind of old block it was.
fn upgrade_block(block: &mut BlockSpec, forced: bool) -> Option<Kind> {
    let mine = kind(block).filter(|kind| {
        let old = forced || block.params.keys().any(|key| only_old(*kind, key));
        old && match kind {
            #[cfg(feature = "fx")]
            Kind::Eq => {
                eq(block);
                true
            }
            Kind::Nam => {
                nam(block);
                true
            }
            #[allow(unreachable_patterns)]
            _ => false,
        }
    });
    // A fallback's macros name the block's id too.
    let fallback = block.fallback.as_deref_mut().and_then(|fallback| upgrade_block(fallback, forced));
    mine.or(fallback)
}

/// The NAM's trims: `input` and `output` are `input_db` and `output_db`.
fn nam(block: &mut BlockSpec) {
    for old in ["input", "output"] {
        if let (Some(value), Some((new, _))) = (block.params.remove(old), renamed(Kind::Nam, old)) {
            block.params.entry(new).or_insert(value);
        }
    }
}

/// An `eq` block's old engine values as the contract's.
#[cfg(feature = "fx")]
fn eq(block: &mut BlockSpec) {
    use plugin_processors::eq::legacy;

    let table = legacy::targets();
    // What the old engine held before the block's values: every default
    // through its knob's taper and back (a built block hands each
    // parameter its value that way, defaults too: a Q of 0.707 arrived as
    // 0.7070001).
    let mut old: Vec<f32> = table.iter().map(|spec| spec.modulated(spec.default, 0.0)).collect();
    let mut named_bands = [false; legacy::BANDS];
    let mut named_globals = [false; 2];
    let keys: Vec<String> = block.params.keys().filter(|key| legacy::is_old(key)).cloned().collect();
    for key in keys {
        let Some(value) = block.params.remove(&key) else { continue };
        let Some(index) = table.iter().position(|t| t.id == key) else {
            continue;
        };
        let spec = &table[index];
        // What the old engine was given: the value clamped to its range
        // and run through its taper, as a block's value always was.
        old[index] = spec.modulated(spec.clamp(dsp_core::num::narrow(value)), 0.0);
        match index.checked_sub(legacy::BANDS * legacy::FIELDS) {
            Some(global) => named_globals[global] = true,
            None => named_bands[index / legacy::FIELDS] = true,
        }
    }
    let ids = plugin_processors::eq::targets();
    for (at, (position, value)) in legacy::contract_values(&old).into_iter().enumerate() {
        let write = match at.checked_sub(legacy::BANDS * 6) {
            Some(global) => named_globals[global],
            // Every band's on (the contract's first two start on); the
            // rest of the bands the block named.
            None => at % 6 == 0 || named_bands[at / 6],
        };
        if write && let Some(id) = ids.get(position) {
            block.params.entry(id.id.to_string()).or_insert(value);
        }
    }
}

#[cfg(test)]
mod tests;
