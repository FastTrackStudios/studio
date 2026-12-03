//! The starter profile.

use signal::{Block, Chain, Layer};

use crate::{Patch, PatchId, Playing, Profile, Stack, StackId, Switch, SwitchBank};

/// A bass rig for a worship set: five scenes on the main switches, Clean,
/// Moog, Crunch, Drive and FLAME; held, switch 1 toggles the boost, switch
/// 2 opens the tuner and switch 5 taps the tempo.
///
/// Every block is the engine's own effect (each has a face and named
/// values), each scene gate, comp, its own blocks, EQ, boost and a
/// limiter; values are starting points, dialled in the block view: the
/// Clean and Crunch are the owner's Aguilar Tone Hammer captures (Full
/// Flat; Bethel), the Signal home's `captures/`; the drives step up the
/// circuits (triode, transistor, fuzz) with
/// their output trimmed to match, Moog's sub a tracking PLL at 70 %, the
/// boost +4 dB.
#[must_use]
pub fn worship_bass() -> Profile {
    let stack = |id: &str, name: &str, colour: &str, blocks: Vec<Block>| Stack {
        id: StackId(id.into()),
        name: name.into(),
        colour: colour.into(),
        patches: vec![Patch {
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
    // The drive: saturation's circuit (its index), drive (0-1), output dB.
    let saturate = |circuit: f64, drive: f64, output: f64| {
        with("drive", "saturation", &[("profile", circuit), ("drive", drive), ("output", output)])
    };
    let front = || vec![b("gate", "gate"), b("comp", "comp")];
    let back = || vec![b("eq", "eq"), boost(), limit()];
    let scene = |blocks: Vec<Block>| front().into_iter().chain(blocks).chain(back()).collect::<Vec<_>>();
    // The owner's Aguilar Tone Hammer captures (NAM), in the Signal home.
    // `output_db` levels it with the other scenes (rig_levels).
    let hammer = |file: &str, name: &str, output_db: f64| Block {
        name: name.into(),
        state: Some(crate::home().join("captures/Aguilar Tone Hammer").join(file).display().to_string()),
        ..with("amp", "nam", &[("output_db", output_db)])
    };
    let stacks = vec![
        stack(
            "clean",
            "Clean",
            "#3b82f6",
            scene(vec![hammer("Full Flat - Gain 5, Bass 5, Mid Level 5, Mid Freq 5, Treble 5.nam", "Tone Hammer", 10.0)]),
        ),
        // A synth bass: a tracking sub (the PLL, an octave down) well under
        // a warm triode.
        stack(
            "moog",
            "Moog",
            "#8b5cf6",
            scene(vec![
                with("octave", "pitch", &[("semitones", -12.0), ("algo", 6.0), ("mix", 0.7)]),
                // +2 dB: level with the others (rig_levels: it was 5 dB under).
                saturate(0.0, 0.35, 2.0),
            ]),
        ),
        // The owner's Bethel Tone Hammer capture.
        stack("crunch", "Crunch", "#f59e0b", scene(vec![hammer("Bethel tone hammer.nam", "Tone Hammer (Bethel)", -5.0)])),
        // The transistor, pushed.
        stack("drive", "Drive", "#f97316", scene(vec![saturate(5.0, 0.6, -5.0)])),
        // The fuzz circuit, nearly flat out.
        stack("flame", "FLAME", "#ef4444", scene(vec![saturate(6.0, 0.85, -8.0)])),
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
    }
}

/// A stereo chain of `blocks` in one layer.
fn chain(name: &str, blocks: Vec<Block>) -> Chain {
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
        macros: Vec::new(),
        bypass: false,
    }
}
