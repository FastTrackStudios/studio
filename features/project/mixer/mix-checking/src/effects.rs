//! Effects that are there and do nothing: bypassed ones, ones that are on and
//! change nothing, and keys that do nothing.
//!
//! "Changes nothing" is said only of what is sure from its settings: an effect
//! of ours heard at 0 %, a gain at 0 dB, an EQ with no band up, down or
//! cutting. A compressor that never reaches its threshold isn't found here.

use automation::Envelope;
use effect_chains::{OwnedChain, Owner};
use eq::id;
use parameters::{Holder, Parameter, ParameterId, Unit};
use plugin_host::Format;
use project::ProjectState;
use signal::Block;

use crate::{Finding, Kind, Settings, counted, listed, owner_name, owner_tracks};

pub(crate) fn check(project: &ProjectState, settings: Settings<'_>) -> Vec<Finding> {
    let mut found = Vec::new();
    for owned in project.effects.chains() {
        found.extend(keys(project, owned.owner));
        found.extend(idle(project, owned, settings));
        found.extend(bypassed(project, owned));
    }
    found
}

fn called(block: &Block) -> String {
    if block.name.is_empty() {
        block.kind.processor().id
    } else {
        block.name.clone()
    }
}

fn slot(block: &Block) -> Option<u64> {
    block.id.parse().ok()
}

fn keys(project: &ProjectState, owner: Owner) -> Vec<Finding> {
    let one = |fault: effect_keying::KeyFault| {
        let (_, _, block) = project.effects.block(fault.slot)?;
        Some(Finding {
            key: format!("key:{}", fault.slot),
            kind: Kind::Key,
            tracks: owner_tracks(project, owner),
            slot: Some(fault.slot),
            what: format!("{} on {} {fault}", called(block), owner_name(project, owner)),
            why: match fault.why {
                effect_keying::Why::NothingFeeds | effect_keying::Why::Muted(_) => {
                    "It hears silence, so it never acts as it's set to: a gate stays shut, a compressor never turns down."
                }
                effect_keying::Why::NothingListens(_) | effect_keying::Why::BandsStandStill(_) => {
                    "The other track was sent here to move this effect, and it doesn't."
                }
            }
            .into(),
            fix: None,
            intended: false,
        })
    };
    effect_keying::faults(project, owner).into_iter().filter_map(one).collect()
}

/// Every block of `owned` with whether it's off.
fn blocks(owned: &OwnedChain) -> impl Iterator<Item = (&Block, bool)> {
    let of = move |layer| move |block| (block, owned.chain.is_block_off(layer, block));
    owned.chain.lanes.iter().flat_map(move |layer| layer.blocks.iter().map(of(layer)))
}

fn bypassed(project: &ProjectState, owned: &OwnedChain) -> Option<Finding> {
    // One kept under the one that stands in for it is meant to be off.
    let stood_in: Vec<&str> = blocks(owned).filter_map(|(block, _)| block.replaces.as_deref()).collect();
    let off: Vec<&Block> = blocks(owned)
        .filter(|(block, off)| *off && !stood_in.contains(&block.id.as_str()) && !is_moved(project, block))
        .map(|(block, _)| block)
        .collect();
    // A whole chain on the master put by: a mastering chain while mixing.
    if matches!(owned.owner, Owner::Master | Owner::Mastering) && off.len() == blocks(owned).count() {
        return None;
    }
    (!off.is_empty()).then(|| {
        let whose = owner_name(project, owned.owner);
        let names: Vec<String> = off.iter().map(|block| called(block)).collect();
        let ids: Vec<&str> = off.iter().map(|block| block.id.as_str()).collect();
        Finding {
            key: format!("bypassed:{}", ids.join(",")),
            kind: Kind::BypassedEffects,
            tracks: owner_tracks(project, owned.owner),
            slot: off.first().filter(|_| off.len() == 1).and_then(|block| slot(block)),
            what: format!(
                "{whose} has {}: {}. {}",
                counted(off.len(), "bypassed effect"),
                listed(&names),
                if off.len() == 1 { "Is it left over?" } else { "Are they left over?" }
            ),
            why: "They're off, so nothing of them is heard; they only hide which effects are at work. Nothing is taken out for you: keep what you may come back to.".into(),
            fix: None,
            intended: false,
        }
    })
}

/// Whether something moves `block` as the song plays, or from elsewhere: what
/// it's set to now isn't all it does.
fn is_moved(project: &ProjectState, block: &Block) -> bool {
    let ridden = |envelope: &Envelope| slot(block).is_some_and(|slot| envelope.target.holder == Holder::Slot(slot));
    let by_a_macro = |owned: &OwnedChain| {
        let mut targets = owned.chain.macros.iter().flat_map(|one| &one.targets);
        targets.any(|target| target.block == block.id)
    };
    !block.modulation.is_empty() || project.automation.envelopes().iter().any(ridden) || project.effects.chains().iter().any(by_a_macro)
}

fn idle(project: &ProjectState, owned: &OwnedChain, settings: Settings<'_>) -> Option<Finding> {
    let idle: Vec<(&Block, &str)> = blocks(owned)
        .filter(|(block, off)| !off && !is_moved(project, block))
        .filter_map(|(block, _)| Some((block, does_nothing(block, settings)?)))
        .collect();
    (!idle.is_empty()).then(|| {
        let names: Vec<String> = idle.iter().map(|(block, why)| format!("{} ({why})", called(block))).collect();
        let ids: Vec<&str> = idle.iter().map(|(block, _)| block.id.as_str()).collect();
        Finding {
            key: format!("idle:{}", ids.join(",")),
            kind: Kind::IdleEffect,
            tracks: owner_tracks(project, owned.owner),
            slot: idle.first().filter(|_| idle.len() == 1).and_then(|(block, _)| slot(block)),
            what: format!(
                "{} has {} on that change{} nothing: {}",
                owner_name(project, owned.owner),
                counted(idle.len(), "effect"),
                if idle.len() == 1 { "s" } else { "" },
                listed(&names)
            ),
            why: "As set, what goes in comes out the same, and nothing moves it while the song plays.".into(),
            fix: None,
            intended: false,
        }
    })
}

/// Why `block`, which is on, changes nothing; none where that isn't sure.
fn does_nothing(block: &Block, settings: Settings<'_>) -> Option<&'static str> {
    let processor = block.kind.processor();
    // A trigger is there for the notes it makes.
    if processor.format != Format::BuiltIn || processor.id == "drum-trigger" {
        return None;
    }
    if block.wet == 0.0 {
        return Some("none of it is heard: its mix is at 0 %");
    }
    match processor.id.as_str() {
        "gain" => {
            let all = settings(block)?;
            let untouched = all.iter().all(|(one, held)| *held == one.default);
            let level = all.iter().find(|(one, _)| one.unit == Unit::Decibels)?.1;
            (untouched && level == 0.0).then_some("0 dB")
        }
        "eq" => is_flat(block, &settings(block)?).then_some("no band is up, down or cutting"),
        _ => None,
    }
}

/// Whether an EQ passes everything as it came: one clean stage, its output
/// untouched, and each band that's on a shape that reads its gain, at 0 dB
/// with no dynamic range.
fn is_flat(block: &Block, all: &[(Parameter, f64)]) -> bool {
    /// What else of the whole EQ colours or moves the sound.
    const WHOLE: [&str; 8] = [
        id::MODEL,
        id::OUTPUT,
        id::DELTA,
        id::AUTO_GAIN,
        id::CHARACTER,
        id::OUTPUT_PAN,
        id::PHASE_MODE,
        id::PHASE_INVERT,
    ];
    /// Shapes that do nothing at 0 dB; the rest cut whatever their gain.
    const BY_GAIN: [&str; 7] = [
        "Bell",
        "Low Shelf",
        "High Shelf",
        "Tilt Shelf",
        "Flat Tilt",
        "Band Shelf",
        "Shelf Alt",
    ];
    let find = |wanted: &str| {
        all.iter()
            .find(|(one, _)| matches!(&one.id, ParameterId::Name(name) if name == wanted))
    };
    let set = |wanted: &str| find(wanted).map(|(_, held)| *held);
    // A stage after the first is listed nowhere here.
    let staged = (2..=eq::MAX_STAGES).any(|stage| block.params.keys().any(|key| key.starts_with(&format!("s{stage}_"))));
    let untouched = WHOLE.iter().all(|name| find(name).is_some_and(|(one, held)| *held == one.default));
    let band_flat = |band: usize| {
        let value = |name: &str| set(&eq::band_id(name, band));
        let heard = value(id::BAND_ON) != Some(0.0) && value(id::BAND_BYPASS) == Some(0.0);
        let shape = value(id::BAND_SHAPE).and_then(|shape| eq::SHAPES.get(shape.round() as usize));
        let still = [id::BAND_GAIN, id::BAND_DYN_RANGE, id::BAND_SPECTRAL]
            .iter()
            .all(|name| value(name) == Some(0.0));
        !heard || still && shape.is_some_and(|shape| BY_GAIN.contains(shape))
    };
    !staged && untouched && (0..eq::BANDS).all(band_flat)
}
