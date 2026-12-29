//! The starter profile.

use alloc::{borrow::ToOwned, format, vec, vec::Vec};

use signal::{Block, Chain, Layer};

use crate::{Patch, PatchId, Playing, Profile, Stack, StackId, Switch, SwitchBank};

/// A bass rig for a worship set: five scenes on the main switches, Clean,
/// Moog, Crunch, Drive and FLAME; held, switch 1 toggles the boost, switch
/// 2 opens the tuner and switch 5 taps the tempo.
///
/// David Funk's worship bass rig, emulated: the Aguilar Tone Hammer
/// always (the owner's captures: Full Flat; Bethel for Crunch), the JHS
/// Kilt (his captures: v2 OD gain 5 for Drive, v1 Fuzz for FLAME) and the
/// MicroSynth (a tracking sub, the nearest block) in combinations. Each
/// scene is gate, comp, its pedals, EQ, a +4 dB boost and a limiter;
/// values are starting points, dialled in the block view.
///
/// `captures` is the folder its captures are in (the Signal home's
/// `captures`, as the files store says): each capture block names
/// `<captures>/<pedal>/<file>`.
#[must_use]
pub fn worship_bass(captures: &str) -> Profile {
    let stack = |id: &str, name: &str, colour: &str, blocks: Vec<Block>| Stack {
        id: StackId(id.into()),
        name: name.into(),
        colour: colour.into(),
        patches: vec![Patch {
            modules: Default::default(),
            variations: Default::default(),
            id: PatchId(id.into()),
            name: name.into(),
            chain: chain(name, blocks),
        }],
        playing_patch: 0,
    };
    fn b(id: &str, kind: &str) -> Block {
        Block::signal(id, kind)
    }
    // Values are plain, in each block's own units; a choice is its index.
    let with = |id: &str, kind: &str, values: &[(&str, f64)]| Block {
        params: values.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
        ..b(id, kind)
    };
    // A clean +4 dB: a flat EQ's output, held on switch 1 (bypassed until).
    let boost = || Block {
        name: "Boost".into(),
        bypass: true,
        ..with("boost", "eq", &[("output_gain", 4.0)])
    };
    // Last in every patch: a ceiling, so nothing clips the house.
    let limit = || Block {
        name: "Limit".into(),
        ..b("limit", "limiter")
    };
    // The gate low (its own default, -30 dBFS, chokes a bass's sustain):
    // only the hum between notes.
    let front = || vec![with("gate", "gate", &[("threshold", GATE_THRESHOLD)]), b("comp", "comp")];
    let back = || vec![b("eq", "eq"), boost(), limit()];
    let scene = |blocks: Vec<Block>| front().into_iter().chain(blocks).chain(back()).collect::<Vec<_>>();
    // The owner's captures (NAM), in the Signal home's `captures/`.
    // `output_db` levels each scene with the others (rig_levels).
    let capture = |folder: &str, file: &str, id: &str, name: &str, output_db: f64| Block {
        name: name.into(),
        state: Some(format!("{captures}/{folder}/{file}")),
        ..with(id, "nam", &[("output_db", output_db)])
    };
    let hammer = |file: &str, name: &str, output_db: f64| capture("Aguilar Tone Hammer", file, "hammer", name, output_db);
    let flat = |output_db| {
        hammer(
            "Full Flat - Gain 5, Bass 5, Mid Level 5, Mid Freq 5, Treble 5.nam",
            "Tone Hammer",
            output_db,
        )
    };
    let kilt = |file: &str, name: &str, output_db: f64| capture("JHS Kilt", file, "kilt", name, output_db);
    // The MicroSynth, as near as the engine has: a tracking sub an octave
    // down (the PLL), well up in the mix. No filter sweep yet.
    let microsynth = || Block {
        name: "MicroSynth".into(),
        ..with("synth", "pitch", &[("semitones", -12.0), ("algo", 6.0), ("mix", 0.7)])
    };
    // David Funk's worship rig: the Tone Hammer always, the Kilt and the
    // MicroSynth in combinations (the synth first, tracking a clean signal).
    let stacks = vec![
        stack("clean", "Clean", "#3b82f6", scene(vec![flat(10.0)])),
        stack("moog", "Moog", "#8b5cf6", scene(vec![microsynth(), flat(12.5)])),
        stack(
            "crunch",
            "Crunch",
            "#f59e0b",
            scene(vec![hammer("Bethel tone hammer.nam", "Tone Hammer (Bethel)", -5.0)]),
        ),
        stack(
            "drive",
            "Drive",
            "#f97316",
            scene(vec![kilt("JHS Kilt v2 OD gain 5.nam", "Kilt (OD 5)", -6.5), flat(0.0)]),
        ),
        stack(
            "flame",
            "FLAME",
            "#ef4444",
            scene(vec![
                microsynth(),
                kilt("JHS Kilt v1 Fuzz gain 3.nam", "Kilt (Fuzz)", -10.0),
                flat(0.0),
            ]),
        ),
    ];
    let on = |id: &str| Switch::Stack(StackId(id.into()));
    Profile {
        name: "Worship Bass".into(),
        stacks,
        switches: SwitchBank {
            main: [on("clean"), on("moog"), on("crunch"), on("drive"), on("flame")],
            hold: [
                Switch::Toggle {
                    name: "Boost".into(),
                    patch_block: "boost".into(),
                },
                Switch::Tuner,
                Switch::Empty,
                Switch::Empty,
                Switch::TapTempo,
            ],
        },
        playing: Playing {
            stack: StackId("clean".into()),
            patch: PatchId("clean".into()),
        },
        tempo_bpm: 120.0,
        layout: Vec::new(),
    }
}

/// A bass's gate threshold, dBFS: only the hum between notes.
pub(crate) const GATE_THRESHOLD: f64 = -60.0;

/// A stereo chain of `blocks` in one layer.
fn chain(name: &str, blocks: Vec<Block>) -> Chain {
    let macros = macros_for(&blocks);
    Chain {
        name: name.into(),
        inputs: 2,
        outputs: 2,
        lanes: vec![Layer {
            name: "Main".into(),
            input: vec![0, 1],
            output: 0,
            blocks,
            ..Layer::default()
        }],
        macros,
        bypass: false,
        macro_set: Default::default(),
    }
}

/// The bass starter's own blocks: a chain with one is the bass's.
pub(crate) const BASS_BLOCKS: [&str; 3] = ["synth", "kilt", "hammer"];
/// The knobs [`macros_for`] makes.
pub(crate) const BASS_KNOBS: [&str; 6] = ["Gate", "Comp", "Pitch", "Drive", "Boost", "Output"];

/// The macro bar's knobs for a chain of `blocks`: one for each that it has
/// (old Signal's names), each on one parameter between two plain values,
/// set where that parameter already is so the first touch doesn't jump.
pub(crate) fn macros_for(blocks: &[Block]) -> Vec<signal::Macro> {
    // (knob, block, parameter, value at 0, at 1, the parameter's default)
    const KNOBS: [(&str, &str, &str, f32, f32, f32); 6] = [
        ("Gate", "gate", "threshold", -70.0, -30.0, -30.0),
        ("Comp", "comp", "threshold", 0.0, -36.0, -20.0),
        ("Pitch", "synth", "mix", 0.0, 1.0, 0.5),
        ("Drive", "kilt", "input_db", 0.0, 12.0, 0.0),
        ("Boost", "boost", "output_gain", 0.0, 10.0, 0.0),
        ("Output", "limit", "in_gain", -12.0, 12.0, 0.0),
    ];
    KNOBS
        .iter()
        .filter_map(|&(name, block, param, min, max, default)| {
            let found = blocks.iter().find(|b| b.id == block)?;
            #[allow(clippy::cast_possible_truncation)]
            let now = found.params.get(param).map_or(default, |v| *v as f32);
            let at = f64::from(((now - min) / (max - min)).clamp(0.0, 1.0));
            Some(signal::Macro {
                name: name.into(),
                targets: vec![signal::MacroTarget {
                    lane: "Main".into(),
                    block: block.into(),
                    param: param.into(),
                    mode: signal::MacroMode::Set,
                    min,
                    max,
                    ..Default::default()
                }],
                value: parameters::Normalized::new(at),
                ..Default::default()
            })
        })
        .collect()
}
