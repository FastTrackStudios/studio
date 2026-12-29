//! Old Signal's macro bar: its sixteen knobs, in its order —
//!
//!   Gate · Pre-Comp · Pitch · Drive · Gain · Tone · Comp · Mod
//!   Motion · Boost · Delay · Reverb · Space · Clarity · Width · Output
//!
//! — each on the parameters old Studio's guitar `macros.rs` (`build`) put
//! it on, as the new blocks have them (by the ids the importer and the
//! starters give them). Old Signal moved a parameter along a curve from
//! where the patch had it; here each is a straight line between two plain
//! values through where the patch has it, so a knob at rest plays the
//! patch as it is: the bar never changes a sound until it is turned.
//!
//! A knob the patch has nothing for stays on the bar, moving nothing (old
//! Signal drew it "off"). Old Signal kept each patch's knob positions as
//! offsets from rest (−1 to 1, its library's `macros`): [`set_offset`]
//! turns a knob there.

use alloc::{string::String, vec::Vec};

use signal::{Block, Chain, Macro, MacroMode, MacroTarget};

use crate::Profile;

/// How a parameter moves with its knob.
#[derive(Clone, Copy)]
enum Move {
    /// Plus or minus this much of its own units around where it is (old
    /// `Curve::Add`; negative: down as the knob goes up).
    Add(f32),
    /// Toward 0 below rest and 1 above (old `Curve::Lin`, a 0–1 param).
    Lin,
    /// A wet level: none to twice where it is (old Signal's wet scale).
    Wet,
    /// Its share of the way to 0 and 1 (old `Curve::Lin` with a depth).
    Some(f32),
}

/// `(block ids, parameter, move)`: every block of the ids the chain has.
type Aim = (&'static [&'static str], &'static str, Move);

const POST_MOD: &[&str] = &["chorus", "flanger", "vibrato", "phaser"];
const DELAYS: &[&str] = &["delay", "delay2"];
const VERBS: &[&str] = &["verb", "verb2"];

/// Each knob: its name and what it moves (old `build`, knob by knob).
const KNOBS: [(&str, &[Aim]); 16] = [
    // The gate's threshold: more gate, a higher threshold.
    ("Gate", &[(&["gate"], "threshold", Move::Add(12.0))]),
    // More compression: the threshold down.
    ("Pre-Comp", &[(&["precomp"], "threshold", Move::Add(-12.0))]),
    // The octaves' blend.
    ("Pitch", &[(&["pitch", "harmonizer", "synth"], "mix", Move::Lin)]),
    // The drive board, every stage: a capture's input, a saturator's drive.
    (
        "Drive",
        &[
            (
                &["boost-pedal", "drive-1", "drive-2", "drive-3", "kilt"],
                "input_db",
                Move::Add(12.0),
            ),
            (&["boost-pedal", "drive-1", "drive-2", "drive-3", "drive"], "drive", Move::Lin),
        ],
    ),
    // The amps' drive: their captures' input.
    ("Gain", &[(&["amp", "amp-r", "hammer"], "input_db", Move::Add(12.0))]),
    // A dark ↔ bright tilt on the Amp EQ (its lowest and highest bands: see `tone`).
    ("Tone", &[]),
    ("Comp", &[(&["comp"], "threshold", Move::Add(-12.0))]),
    // Depth and mix of the modulation after the amp.
    ("Mod", &[(POST_MOD, "depth", Move::Lin), (POST_MOD, "mix", Move::Lin)]),
    // The tremolo's depth.
    ("Motion", &[(&["trem"], "depth", Move::Lin)]),
    // The boost's level, ±6 dB.
    (
        "Boost",
        &[(&["boost"], "output_gain", Move::Add(6.0)), (&["boost"], "gain_db", Move::Add(6.0))],
    ),
    // How strong: the delays' feedback and level.
    ("Delay", &[(DELAYS, "feedback", Move::Some(0.65)), (DELAYS, "mix", Move::Wet)]),
    // How big: the reverbs' decay and level.
    ("Reverb", &[(VERBS, "decay", Move::Some(0.65)), (VERBS, "mix", Move::Wet)]),
    // The whole wash: wet levels, a little feedback and decay.
    (
        "Space",
        &[
            (DELAYS, "mix", Move::Wet),
            (VERBS, "mix", Move::Wet),
            (DELAYS, "feedback", Move::Some(0.3)),
            (VERBS, "decay", Move::Some(0.3)),
        ],
    ),
    // The wet ducking under the playing.
    ("Clarity", &[(DELAYS, "duck", Move::Lin), (VERBS, "duck", Move::Lin)]),
    // 0 = mono: the reverbs' and the modulation's width.
    ("Width", &[(VERBS, "width", Move::Wet), (POST_MOD, "width", Move::Wet)]),
    // The patch's level, ±6 dB.
    (
        "Output",
        &[
            (&["limit"], "in_gain", Move::Add(6.0)),
            (&["trim"], "gain_db", Move::Add(6.0)),
            (&["trim"], "output_gain", Move::Add(6.0)),
        ],
    ),
];

/// The knob names, in the bar's order.
pub const NAMES: [&str; 16] = {
    let mut names = [""; 16];
    let mut i = 0;
    while i < 16 {
        names[i] = KNOBS[i].0;
        i += 1;
    }
    names
};

/// A target on `block`'s `param` (when it has it), its line through where
/// the parameter is now at the knob's middle: every knob rests at 0.5 (old
/// Signal's rest), whatever it moves.
fn aim(block: &Block, param: &str, how: Move) -> Option<MacroTarget> {
    #[allow(clippy::cast_possible_truncation)]
    let now = *block.params.get(param)? as f32;
    let (min, max) = match how {
        Move::Add(span) => (now - span, now + span),
        // As far toward 0 and 1 as stays in 0–1 either way.
        Move::Lin if now < 0.5 => (0.0, 2.0 * now),
        Move::Lin => (2.0f32.mul_add(now, -1.0), 1.0),
        Move::Some(depth) => {
            let d = depth * now.min(1.0 - now).max(0.0);
            (now - d, now + d)
        }
        Move::Wet => (0.0, 2.0 * now),
    };
    // At an end with nowhere to go (a wet level of none): nothing to move.
    if (max - min).abs() < f32::EPSILON {
        return None;
    }
    Some(MacroTarget {
        lane: "Main".into(),
        block: block.id.clone(),
        param: param.into(),
        mode: MacroMode::Set,
        min,
        max,
        ..Default::default()
    })
}

/// The Amp EQ's tilt: its lowest band down as its highest comes up.
fn tone(blocks: &[Block]) -> Vec<MacroTarget> {
    let Some(eq) = blocks.iter().find(|b| b.id == "ampeq") else {
        return Vec::new();
    };
    let bands: Vec<u32> = (1..=8).filter(|n| eq.params.contains_key(&alloc::format!("gain_{n}"))).collect();
    let (Some(low), Some(high)) = (bands.first(), bands.last()) else {
        return Vec::new();
    };
    if low == high {
        return Vec::new();
    }
    [(alloc::format!("gain_{high}"), 9.0), (alloc::format!("gain_{low}"), -9.0)]
        .into_iter()
        .filter_map(|(param, span)| aim(eq, &param, Move::Add(span)))
        .collect()
}

/// Old Signal's sixteen knobs on a chain of `blocks`, each at rest.
#[must_use]
pub fn old_macros(blocks: &[Block]) -> Vec<Macro> {
    KNOBS
        .iter()
        .map(|&(name, aims)| {
            let targets: Vec<MacroTarget> = if name == "Tone" {
                tone(blocks)
            } else {
                aims.iter()
                    .flat_map(|&(ids, param, how)| {
                        ids.iter()
                            .filter_map(move |id| blocks.iter().find(|b| b.id == *id))
                            .filter_map(move |b| aim(b, param, how))
                    })
                    .collect()
            };
            // At rest, its middle; with nothing to move, a level knob off.
            let level = !matches!(name, "Gain" | "Tone" | "Width" | "Output" | "Delay" | "Reverb" | "Space");
            let rest = if targets.is_empty() && level { 0.0 } else { 0.5 };
            Macro {
                name: name.into(),
                targets,
                value: parameters::Normalized::new(rest),
                ..Default::default()
            }
        })
        .collect()
}

/// Old Signal's sixteen knobs on `chain`, every lane's blocks, each target
/// on its block's lane.
#[must_use]
pub fn chain_macros(chain: &Chain) -> Vec<Macro> {
    let blocks: Vec<Block> = chain.lanes.iter().flat_map(|l| l.blocks.iter().cloned()).collect();
    let mut macros = old_macros(&blocks);
    for target in macros.iter_mut().flat_map(|m| m.targets.iter_mut()) {
        if let Some(lane) = chain.lanes.iter().find(|l| l.blocks.iter().any(|b| b.id == target.block)) {
            target.lane.clone_from(&lane.name);
        }
    }
    macros
}

/// Block `id`, new on `chain`, moved by the knobs that move such a block: a
/// knob the chain has takes it on; a chain with none gets the bar.
pub fn connect(chain: &mut Chain, id: &str) {
    let blocks: Vec<Block> = chain.lanes.iter().flat_map(|l| l.blocks.iter().cloned()).collect();
    let bass = blocks.iter().any(|b| crate::starter::BASS_BLOCKS.contains(&b.id.as_str()));
    let bar = if bass {
        crate::starter::macros_for(&blocks)
    } else {
        chain_macros(chain)
    };
    if chain.macros.is_empty() {
        chain.macros = bar;
        return;
    }
    for knob in &mut chain.macros {
        let Some(made) = bar.iter().find(|made| made.name == knob.name) else {
            continue;
        };
        let new: Vec<MacroTarget> = made
            .targets
            .iter()
            .filter(|target| target.block == id)
            .filter(|target| !knob.targets.iter().any(|has| has.block == id && has.param == target.param))
            .cloned()
            .collect();
        if new.is_empty() {
            continue;
        }
        if knob.targets.is_empty() {
            // It moved nothing: where the block is, so a touch doesn't jump.
            knob.value = made.value;
        }
        knob.targets.extend(new);
    }
}

/// Every patch of `profile` given old Signal's knobs (what it had is
/// replaced), each at rest: the Gig profile's, an imported one's.
pub fn give_old_macros(profile: &mut Profile) {
    for patch in profile.stacks.iter_mut().flat_map(|s| s.patches.iter_mut()) {
        patch.chain.macros = chain_macros(&patch.chain);
    }
}

/// Knob `name` of `chain` turned to `offset` from its rest (old Signal's
/// saved position: −1 at 0, 0 at rest, 1 at 1), its targets moved with
/// it. False when the chain has no such knob.
pub fn set_offset(chain: &mut Chain, name: &str, offset: f64) -> bool {
    let Some(knob) = chain.macros.iter_mut().find(|m| m.name.eq_ignore_ascii_case(name)) else {
        return false;
    };
    let rest = knob.value.get();
    let m = offset.clamp(-1.0, 1.0);
    let value = if m >= 0.0 { rest + (1.0 - rest) * m } else { rest + rest * m };
    knob.value = parameters::Normalized::new(value);
    let moved: Vec<(String, String, f32)> = knob
        .targets
        .iter()
        .map(|t| (t.block.clone(), t.param.clone(), t.at(knob.value)))
        .collect();
    for (block, param, plain) in moved {
        if let Some(b) = chain.lanes.iter_mut().flat_map(|l| l.blocks.iter_mut()).find(|b| b.id == block) {
            b.params.insert(param, f64::from(plain));
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::old_macros;

    /// What a slot starts with is moved by the knob of its name.
    #[test]
    fn a_slots_starting_block_has_a_knob() {
        for (kind, id, knob) in [
            ("drive", "drive-1", "Drive"),
            ("limiter", "limit", "Output"),
            ("volume", "trim", "Output"),
            ("vibrato", "vibrato", "Mod"),
        ] {
            let block = crate::blocks::starting(kind, id, kind).expect("a block");
            let made = old_macros(&[block]);
            let moved = made.iter().find(|each| each.name == knob).map_or(0, |knob| knob.targets.len());
            assert!(moved > 0, "{id}: {knob} moves nothing");
        }
    }
}
