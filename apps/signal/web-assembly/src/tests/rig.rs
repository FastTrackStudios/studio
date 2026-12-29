//! The browser's rig, natively: what it makes, refuses and passes through,
//! and a profile played and changed through its control calls. Its sound
//! is held to the desktop engine's by `apps/studio/engine-assembly/src/tests/web_fixtures.rs`
//! and `scripts/test.sh` (the wasm build, in node and in a browser).

use std::sync::Arc;

use crate::{Assets, WebRig, command};
use signal::{Block, Chain, Patches};
use signal_rig_link::Command;

const RATE: u32 = 48_000;
const QUANTUM: u32 = 128;

fn input(frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|n| 0.5 * (n as f32 * 0.03).sin() * (-((n % 12_000) as f32) / 3_000.0).exp())
        .collect()
}

fn play(rig: &mut WebRig, input: &[f32]) -> [Vec<f32>; 2] {
    let (mut left, mut right) = (vec![0.0; input.len()], vec![0.0; input.len()]);
    for start in (0..input.len()).step_by(QUANTUM as usize) {
        let end = (start + QUANTUM as usize).min(input.len());
        rig.process(&input[start..end], &mut left[start..end], &mut right[start..end]);
    }
    [left, right]
}

fn peak(signal: &[f32]) -> f32 {
    signal.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

fn one(block: Block) -> Patches {
    Patches {
        patches: vec![("a/a".into(), Chain::serial("a", vec![block]))],
        playing: "a/a".into(),
    }
}

#[test]
fn every_engine_a_browser_has_is_made_and_sounds() {
    for name in crate::effects::ENGINES.iter().chain(crate::effects::BLOCKS) {
        // The capture and the amp-sim need files: their own test below.
        if matches!(*name, "nam" | "amp-sim") {
            continue;
        }
        let mut rig = WebRig::load(&one(Block::signal("x", *name)), Arc::new(Assets::default()), RATE, QUANTUM)
            .unwrap_or_else(|why| panic!("{name}: {why}"));
        let out = play(&mut rig, &input(24_000));
        assert!(peak(&out[0]).max(peak(&out[1])) > 1e-4, "{name} put out nothing");
    }
}

/// A block dropped into a module on the grid is the block it was: made by
/// its own engine, its values by name.
#[test]
fn a_block_in_a_module_sounds_as_it_does_out_of_it() {
    for name in ["eq", "delay", "modulation", "limiter"] {
        let out = [None, Some("Drive".to_owned())].map(|module| {
            let mut block = Block {
                module,
                ..Block::signal("x", name)
            };
            if name == "eq" {
                block.params.insert("output_gain".into(), -12.0);
            }
            let mut rig =
                WebRig::load(&one(block), Arc::new(Assets::default()), RATE, QUANTUM).unwrap_or_else(|why| panic!("{name}: {why}"));
            peak(&play(&mut rig, &input(12_000))[0])
        });
        assert!((out[0] - out[1]).abs() < 1e-3, "{name}: {out:?}");
    }
}

/// A name the limiter doesn't have is left out, not the limiter with it
/// (studio-engine's rule).
#[test]
fn a_block_with_a_name_it_doesnt_have_plays_with_its_other_values() {
    let heard = |values: &[(&str, f64)]| {
        let mut block = Block::signal("x", "limiter");
        block.params.extend(values.iter().map(|(name, value)| ((*name).to_owned(), *value)));
        let mut rig = WebRig::load(&one(block), Arc::new(Assets::default()), RATE, QUANTUM).expect("the rig");
        play(&mut rig, &input(12_000))
    };
    let wanted = heard(&[("ceiling", -30.0)]);
    assert!(peak(&wanted[0]) < 0.5 * peak(&heard(&[])[0]), "the ceiling is heard");
    assert_eq!(heard(&[("ceiling", -30.0), ("input", 6.0)]), wanted);
}

#[test]
fn a_block_a_browser_cannot_make_refuses_the_rig_naming_it() {
    let Err(why) = WebRig::load(
        &one(Block::signal("mic", "mic-modeling")),
        Arc::new(Assets::default()),
        RATE,
        QUANTUM,
    ) else {
        panic!("mic-modeling made in a browser")
    };
    assert!(why.to_string().contains("mic"), "{why}");
}

#[test]
fn a_capture_not_fetched_passes_its_sound_through() {
    let patches = one(Block {
        state: Some("/nowhere/amp.nam".into()),
        ..Block::signal("amp", "nam")
    });
    assert_eq!(Assets::wanted(&patches), vec!["/nowhere/amp.nam".to_owned()]);
    let mut rig = WebRig::load(&patches, Arc::new(Assets::default()), RATE, QUANTUM).unwrap();
    let out = play(&mut rig, &input(4_800));
    assert!(peak(&out[0]) > 0.1, "the capture's input went through");
}

#[test]
fn a_profile_plays_its_patches_switched_and_changed_by_command() {
    let patches = Patches {
        patches: vec![
            (
                "clean/clean".into(),
                Chain::serial("clean", vec![Block::signal("eq", "eq"), Block::signal("comp", "comp")]),
            ),
            ("drive/drive".into(), Chain::serial("drive", vec![Block::signal("drive", "drive")])),
        ],
        playing: "clean/clean".into(),
    };
    let mut rig = WebRig::load(&patches, Arc::new(Assets::default()), RATE, QUANTUM).unwrap();
    let control = rig.control().clone();
    assert_eq!(
        command::loaded(&control)["patches"],
        serde_json::json!(["clean/clean", "drive/drive"])
    );
    command::control(&control, Command::Play("drive/drive".into())).unwrap();
    assert_eq!(control.playing(), "drive/drive");
    assert!(command::control(&control, Command::Play("no/such".into())).is_err());
    command::control(
        &control,
        Command::Bypass {
            patch: "clean/clean".into(),
            block: "eq".into(),
            bypass: true,
        },
    )
    .unwrap();
    assert_eq!(control.bypassed("clean/clean", "eq"), Some(true));
    let out = play(&mut rig, &input(12_000));
    assert!(peak(&out[0]) > 1e-4);
    let state = command::control(&control, Command::State).unwrap();
    assert_eq!(state["playing"], "drive/drive");
}

/// The rig says how late its patch is; the page adds the browser's part.
#[test]
fn the_state_says_how_late_the_patch_is() {
    for (on, late) in [(1.0, 47), (0.0, 0)] {
        let mut limiter = Block::signal("limiter", "limiter");
        limiter.params.insert("true_peak".into(), on);
        let mut rig = WebRig::load(&one(limiter), Arc::new(Assets::default()), RATE, QUANTUM).unwrap();
        let control = rig.control().clone();
        play(&mut rig, &input(480));
        let state = command::control(&control, Command::State).unwrap();
        assert_eq!(state["round_trip_frames"], late);
    }
}

/// A synth in a layer, played: heard while the key is down and let go after.
#[test]
fn a_synth_in_a_layer_plays_the_keys() {
    for name in crate::effects::INSTRUMENTS {
        assert!(Block::signal("x", *name).kind.is_instrument(), "{name}");
        let mut rig = WebRig::load(&one(Block::signal("x", *name)), Arc::new(Assets::default()), RATE, QUANTUM)
            .unwrap_or_else(|why| panic!("{name}: {why}"));
        let mut plays = |keys: &[midi::MidiEvent], frames: usize| {
            let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
            rig.play(&vec![0.0; frames], keys, &mut left, &mut right);
            peak(&left)
        };
        assert_eq!(plays(&[], 4_800), 0.0, "{name} sounds with no key down");
        assert!(
            plays(&[midi::MidiEvent::note_on(1_000, 0, 60, 100)], 9_600) > 1e-3,
            "{name} put out nothing"
        );
        plays(&[midi::MidiEvent::note_off(0, 0, 60)], 5 * RATE as usize);
        assert!(plays(&[], 4_800) < 1e-4, "{name} hangs");
    }
}

/// A guitar rig, a keyboard plugged in beside it.
#[test]
fn a_rig_without_an_instrument_sounds_the_same_whatever_is_played() {
    for name in ["pitch-correction", "eq", "saturation", "bass-enhancer"] {
        let [quiet, played] = [false, true].map(|played| {
            let mut rig = WebRig::load(&one(Block::signal("x", name)), Arc::new(Assets::default()), RATE, QUANTUM)
                .unwrap_or_else(|why| panic!("{name}: {why}"));
            let (mut left, mut right) = (vec![0.0; 24_000], vec![0.0; 24_000]);
            let keys = [midi::MidiEvent::note_on(100, 0, 61, 100), midi::MidiEvent::note_on(200, 0, 66, 100)];
            rig.play(&input(24_000), if played { &keys } else { &[] }, &mut left, &mut right);
            left
        });
        assert!(quiet == played, "{name} heard the keyboard");
    }
}
