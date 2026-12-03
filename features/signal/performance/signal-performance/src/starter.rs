//! The starter profile.

use signal::{Block, Chain, Layer};

use crate::{Patch, PatchId, Playing, Profile, Stack, StackId, Switch, SwitchBank};

/// A bass rig for a worship set: Clean, Drive, Sub and Ambient on main
/// switches 1–4, tap tempo on 5; held, switch 1 toggles the boost and
/// switch 2 opens the tuner.
///
/// Every block is at its defaults: values are starting points, dialled in
/// the block view.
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
    let b = Block::signal;
    let boost = || Block {
        bypass: true,
        ..b("boost", "gain")
    };
    let stacks = vec![
        stack(
            "clean",
            "Clean",
            "#3b82f6",
            vec![b("gate", "gate"), b("comp", "comp"), b("eq", "eq"), boost()],
        ),
        stack(
            "drive",
            "Drive",
            "#f59e0b",
            vec![b("gate", "gate"), b("comp", "comp"), b("drive", "drive"), b("eq", "eq"), boost()],
        ),
        // The octave-down block isn't in Signal yet: Sub is the clean chain
        // until it is.
        stack(
            "sub",
            "Sub",
            "#8b5cf6",
            vec![b("gate", "gate"), b("comp", "comp"), b("eq", "eq"), boost()],
        ),
        stack(
            "ambient",
            "Ambient",
            "#14b8a6",
            vec![
                b("comp", "comp"),
                b("eq", "eq"),
                b("delay", "delay"),
                b("reverb", "reverb"),
                boost(),
            ],
        ),
    ];
    let on = |id: &str| Switch::Stack(StackId(id.into()));
    Profile {
        name: "Worship Bass".into(),
        stacks,
        switches: SwitchBank {
            main: [on("clean"), on("drive"), on("sub"), on("ambient"), Switch::TapTempo],
            hold: [
                Switch::Toggle {
                    name: "Boost".into(),
                    patch_block: "boost".into(),
                },
                Switch::Tuner,
                Switch::Empty,
                Switch::Empty,
                Switch::Empty,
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
