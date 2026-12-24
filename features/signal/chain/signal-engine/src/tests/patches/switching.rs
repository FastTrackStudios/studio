//! Switching, muting, rebuilding and setting the rig, by hand: blocks
//! played into it on this thread, its output compared frame by frame.
//! Ported from `studio-engine`'s `rig` tests, on made-up blocks.

use crate::patches::{PatchesControl, PatchesProcessor, build};
use audio::Audio;
use midi::{Midi, MidiEvent};
use processor::{Format, Rig};
use signal::HEARD_FRAMES;
use signal::{Patches, PatchesError};
use time::Block;

use crate::tests::blocks::{chain, make, making};

const FORMAT: Format = Format {
    max_frames: 128,
    channels: 2,
    events: 256,
};

fn rig(patches: Vec<(&str, signal::Chain)>, playing: &str) -> (std::sync::Arc<PatchesControl>, PatchesProcessor) {
    let patches = Patches {
        patches: patches.into_iter().map(|(id, chain)| (id.to_owned(), chain)).collect(),
        playing: playing.into(),
    };
    build(&patches, making(), make()).expect("the rig builds")
}

/// `gain` blocks at `level`.
fn at(level: f64) -> signal::Chain {
    let mut chain = chain(&[("g", "gain")]);
    chain.lanes[0].blocks[0].params.insert("gain".into(), level);
    chain
}

/// Blocks of a steady 0.5 through `rig`, `before(n)` called before block
/// `n`: every frame of its first output channel.
fn play(rig: &mut PatchesProcessor, blocks: u64, mut before: impl FnMut(u64)) -> Vec<f32> {
    let mut buffers = Rig::new(rig, &FORMAT);
    let mut heard = Vec::new();
    for n in 0..blocks {
        before(n);
        if let Some(input) = buffers.input::<Audio>(0) {
            for channel in input.channels_mut() {
                channel[..128].fill(0.5);
            }
        }
        buffers.run(rig, &Block::new(n * 128, 128, making().rate));
        heard.extend_from_slice(&buffers.output::<Audio>(0).expect("an output").channel(0)[..128]);
    }
    heard
}

fn largest_step(heard: &[f32]) -> f32 {
    heard.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max)
}

/// Two patches at different levels; a switch fades between them with no
/// step: no sample moves further than the fade allows.
#[test]
fn a_switch_fades_with_no_step_and_lands_on_the_new_patch() {
    let (control, mut rig) = rig(vec![("a/1", at(1.0)), ("b/1", at(0.4))], "a/1");
    let heard = play(&mut rig, 40, |n| {
        if n == 10 {
            assert!(control.play("b/1"));
        }
    });
    assert_eq!(control.playing(), "b/1");
    assert!(largest_step(&heard) < 0.01, "a step of {}", largest_step(&heard));
    assert!((heard[9 * 128] - 0.5).abs() < 1e-6, "patch a before the switch");
    assert!((heard[heard.len() - 1] - 0.2).abs() < 1e-6, "patch b after it");
    assert!(control.take_peak() > 0.1, "the rig sounds");
    assert_eq!(control.blocks(), 40);
}

/// The tuner's mute fades the instrument out of the chain (no step) and
/// back; the tuner hears the instrument all along.
#[test]
fn the_input_mutes_with_a_fade_and_the_tuner_still_hears_it() {
    let (control, mut rig) = rig(vec![("a/1", at(1.0))], "a/1");
    let heard = play(&mut rig, 40, |n| {
        if n == 10 {
            control.mute_input(true);
        }
    });
    assert!(largest_step(&heard) < 0.01, "a step of {}", largest_step(&heard));
    assert!(heard[heard.len() - 1].abs() < 1e-4, "silent into the chain");
    assert!(control.input_muted());
    let tuned = control.heard();
    assert_eq!(tuned.len(), HEARD_FRAMES.min(40 * 128));
    assert!(tuned.iter().all(|s| *s == 0.5), "the tuner hears the instrument, muted or not");
}

/// The playing patch rebuilt with another block, swapped in with the
/// fade: no step, the new block answers, the old patch freed on the
/// control side.
#[test]
fn the_playing_patch_rebuilt_is_swapped_in_with_no_step() {
    let (control, mut rig) = rig(vec![("a/1", at(1.0)), ("b/1", at(1.0))], "a/1");
    let heard = play(&mut rig, 200, |n| {
        if n == 10 {
            let mut more = at(1.0);
            more.lanes[0].blocks.push(signal::Block::signal("c", "gain"));
            control.replace_patch("a/1", &more).expect("rebuilt");
            assert_eq!(control.bypassed("a/1", "c"), Some(false), "the new block answers");
        }
        if n == 20 {
            control.replace_patch("b/1", &at(0.3)).expect("one not playing");
        }
    });
    assert!(largest_step(&heard) < 0.01, "a step of {}", largest_step(&heard));
    assert_eq!(
        control.replace_patch("z/9", &at(1.0)),
        Err(PatchesError::NoPatch { id: "z/9".into() })
    );
    assert!(!rig.retired_ringing(), "the old patch rang out and went back");
}

#[test]
fn bypass_and_values_reach_the_named_block_only() {
    let (control, mut rig) = rig(vec![("a/1", chain(&[("one", "gain"), ("two", "gain")]))], "a/1");
    assert!(control.bypass("a/1", "two", true));
    assert_eq!(control.bypassed("a/1", "two"), Some(true));
    assert_eq!(control.bypassed("a/1", "one"), Some(false));
    assert!(!control.bypass("a/1", "nope", true));
    assert!(!control.play("x/9"));
    assert!(control.set("a/1", "one", "gain", 0.5));
    assert!(!control.set("a/1", "nope", "gain", 0.5));
    let heard = play(&mut rig, 2, |_| {});
    assert!((heard[200] - 0.25).abs() < 1e-6, "one at a half, two bypassed: {}", heard[200]);
}

#[test]
fn a_rig_that_cant_be_built_says_which_block() {
    let build_one = |chain| {
        build(
            &Patches {
                patches: vec![("a/1".into(), chain)],
                playing: "a/1".into(),
            },
            making(),
            make(),
        )
    };
    assert_eq!(build(&Patches::default(), making(), make()).err(), Some(PatchesError::NoPatches));
    assert!(matches!(build_one(chain(&[("x", "nothing")])).err(), Some(PatchesError::Unbuilt { block, .. }) if block == "x"));
    assert!(matches!(build_one(chain(&[("m", "meter")])).err(), Some(PatchesError::TakesNoSound { block, .. }) if block == "m"));
}

#[test]
fn a_patch_playing_unknown_starts_on_the_first() {
    let (control, _rig) = rig(vec![("a/1", at(1.0)), ("b/1", at(1.0))], "nowhere");
    assert_eq!(control.playing(), "a/1");
    assert_eq!(control.patches(), ["a/1", "b/1"]);
}

/// The block's `patch` value picks by place; past the last is refused.
#[test]
fn a_patch_is_picked_by_its_place() {
    let (control, _rig) = rig(vec![("a/1", at(1.0)), ("b/1", at(1.0))], "a/1");
    assert!(control.play_at(1));
    assert_eq!(control.playing(), "b/1");
    assert!(!control.play_at(2));
    assert_eq!(control.playing(), "b/1");
}

/// A `patch` value moved at a frame inside a block (as automation lands
/// it): the switch starts at exactly that frame, with the fade.
#[test]
fn a_patch_value_switches_at_the_frame_it_lands_on() {
    let (control, mut rig) = rig(vec![("a/1", at(1.0)), ("b/1", at(0.0))], "a/1");
    let mut buffers = Rig::new(&rig, &FORMAT);
    let mut heard = Vec::new();
    for n in 0..10u64 {
        if n == 4 {
            // Block 4 is frames 512 to 639: the value lands on frame 549.
            processor::Processor::automate(&mut rig, 512 + 37, 0, 1.0 / signal::LAST_PATCH);
        }
        if let Some(input) = buffers.input::<Audio>(0) {
            for channel in input.channels_mut() {
                channel[..128].fill(0.5);
            }
        }
        buffers.run(&mut rig, &Block::new(n * 128, 128, making().rate));
        heard.extend_from_slice(&buffers.output::<Audio>(0).expect("an output").channel(0)[..128]);
    }
    assert_eq!(control.playing(), "b/1", "the value picked the second patch");
    assert!(
        heard[..549].iter().all(|s| (*s - 0.5).abs() < 1e-6),
        "the first patch to the frame before"
    );
    assert!((heard[549] - 0.5).abs() < 1e-6, "the fade starts at the frame: all of the old one");
    assert!(heard[550] < 0.5, "and moves from the next: {}", heard[550]);
    assert!(heard[heard.len() - 1].abs() < 1e-6, "the second patch (silent) after the fade");
    assert!(largest_step(&heard) < 0.01, "no step: {}", largest_step(&heard));
}

/// Panic fades out at once with no step, stays silent until the patches are
/// built again, and leaves nothing of what rang, in either patch.
#[test]
fn a_panic_cuts_what_rings_and_the_rig_is_heard_again() {
    let (control, mut rig) = rig(vec![("a/1", at(1.0)), ("b/1", at(0.4))], "a/1");
    let heard = play(&mut rig, 60, |n| {
        if n == 5 {
            control.play("b/1");
        }
        if n == 6 {
            control
                .panic(&[("b/1".into(), at(0.4)), ("a/1".into(), at(1.0))])
                .expect("built again");
        }
    });
    assert!(largest_step(&heard) < 0.01, "a step of {}", largest_step(&heard));
    assert!(heard.iter().skip(6 * 128).any(|s| *s == 0.0), "it went silent");
    assert!((heard[heard.len() - 1] - 0.2).abs() < 1e-6, "and is heard again");
    assert!(!rig.retired_ringing());
}

/// A panic that can't build a patch says so, and doesn't leave the rig mute.
#[test]
fn a_panic_that_fails_is_still_let_go_of() {
    let (control, mut rig) = rig(vec![("a/1", at(1.0))], "a/1");
    let heard = play(&mut rig, 60, |n| {
        if n == 6 {
            assert_eq!(
                control.panic(&[("z/9".into(), at(1.0))]),
                Err(PatchesError::NoPatch { id: "z/9".into() })
            );
        }
    });
    assert!((heard[heard.len() - 1] - 0.5).abs() < 1e-6);
}

/// Notes reach a block that listens, on their frame; a block that missed one
/// ending (bypassed meanwhile) doesn't hold it for ever.
#[test]
fn a_blocks_midi_is_the_rigs() {
    let (control, mut rig) = rig(vec![("a", chain(&[("k", "keyed")]))], "a");
    let mut buffers = Rig::new(&rig, &FORMAT);
    let mut run = |n: u64, event: Option<MidiEvent>| {
        for channel in buffers.input::<Audio>(0).expect("an input").channels_mut() {
            channel[..128].fill(0.5);
        }
        let midi = buffers.input::<Midi>(1).expect("the rig takes MIDI");
        midi.clear();
        if let Some(event) = event {
            midi.push(event);
        }
        buffers.run(&mut rig, &Block::new(n * 128, 128, making().rate));
        buffers.output::<Audio>(0).expect("an output").channel(0)[..128].to_vec()
    };
    let note = |offset, status| MidiEvent {
        offset,
        bytes: [status, 60, 100],
    };
    assert!(run(0, None).iter().all(|sample| *sample == 0.0));
    let started = run(1, Some(note(40, 0x90)));
    assert_eq!((started[39], started[40] > 0.0), (0.0, true), "on its frame");
    assert!(run(2, None).iter().all(|sample| *sample > 0.0), "still held");
    assert!(control.bypass("a", "k", true));
    run(3, Some(note(0, 0x80)));
    assert!(control.bypass("a", "k", false));
    assert!(run(4, None).iter().all(|sample| *sample == 0.0), "let go of");
}
