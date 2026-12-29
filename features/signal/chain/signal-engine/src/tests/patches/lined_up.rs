//! A rig in time with the tracks beside it: whatever is switched, what it
//! plays is as late as its slowest patch; played live, as late as itself.

use super::switching::FORMAT;
use crate::patches::{PatchesControl, PatchesProcessor, build};
use crate::tests::blocks::{AHEAD, chain, make, making};
use audio::Audio;
use processor::{Processor as _, Rig};
use signal::{Chain, Patches};
use std::sync::Arc;
use time::Block;

/// Patches `a`, `b`… of these blocks, `a` playing.
fn rig(patches: Vec<Chain>, lined_up: bool) -> (Arc<PatchesControl>, PatchesProcessor) {
    let named = |(n, chain): (usize, Chain)| (char::from(b'a' + n as u8).to_string(), chain);
    let patches = Patches {
        patches: patches.into_iter().enumerate().map(named).collect(),
        playing: "a".into(),
    };
    let (control, processor) = build(&patches, making(), make()).expect("the rig builds");
    control.line_up(lined_up);
    (control, processor)
}

fn turned(ahead: f64) -> Chain {
    let mut chain = chain(&[("t", "turned")]);
    chain.lanes[0].blocks[0].params.insert("ahead".into(), ahead);
    chain
}

/// A tone that never repeats in what's looked at.
fn tone(k: usize) -> f32 {
    (0.5 * (k as f64 * 0.031).sin()) as f32
}

/// Blocks of the tone through `rig`, `before(n, rig)` called before block `n`.
fn play(rig: &mut PatchesProcessor, blocks: u64, mut before: impl FnMut(u64, &mut PatchesProcessor)) -> Vec<f32> {
    let mut buffers = Rig::new(rig, &FORMAT);
    let mut heard = Vec::new();
    for n in 0..blocks {
        before(n, rig);
        if let Some(input) = buffers.input::<Audio>(0) {
            for channel in input.channels_mut() {
                let samples = channel[..128].iter_mut().enumerate();
                samples.for_each(|(k, sample)| *sample = tone(n as usize * 128 + k));
            }
        }
        buffers.run(rig, &Block::new(n * 128, 128, making().rate));
        heard.extend_from_slice(&buffers.output::<Audio>(0).expect("an output").channel(0)[..128]);
    }
    heard
}

/// Every frame of `heard` in `blocks` is the tone `late` frames ago.
fn is_late(heard: &[f32], blocks: std::ops::Range<usize>, late: usize) {
    for k in blocks.start * 128..blocks.end * 128 {
        let expected = k.checked_sub(late).map_or(0.0, tone);
        assert!(
            (heard[k] - expected).abs() < 1e-5,
            "frame {k}: {} against {expected}, {late} late",
            heard[k]
        );
    }
}

/// A block that holds the sound back switched off and on: not a frame
/// moves, not even as it fades.
#[test]
fn a_look_ahead_switched_off_and_on_moves_nothing() {
    let (control, mut rig) = rig(vec![chain(&[("t", "ahead"), ("g", "gain")])], true);
    assert_eq!((rig.latency(), control.holds_back()), (AHEAD as u32, AHEAD as u32));
    let heard = play(&mut rig, 3_000, |n, _| match n {
        10 | 60 => assert!(control.bypass("a", "t", true)),
        40 | 2_900 => assert!(control.bypass("a", "t", false)),
        _ => {}
    });
    is_late(&heard, 0..3_000, AHEAD);
    assert_eq!(control.latency(), 0, "the graph says how late");
}

/// Patches as late as each other: a switch only fades.
#[test]
fn every_patch_is_as_late_as_the_slowest() {
    let (control, mut rig) = rig(vec![chain(&[("g", "gain")]), turned(200.0), chain(&[("t", "ahead")])], true);
    assert_eq!(rig.latency(), 200);
    let heard = play(&mut rig, 120, |n, _| match n {
        30 => assert!(control.play("b")),
        60 => assert!(control.play("c")),
        90 => assert!(control.play("a")),
        _ => {}
    });
    for from in [0, 30, 60, 90] {
        // Past the fade.
        is_late(&heard, from + usize::from(from > 0) * 15..from + 30, 200);
    }
    // Equal power, of a tone with itself: up to 3 dB over it, and no step.
    let step = heard.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(step < 0.031 * 0.5 * 1.5, "a step of {step}");
}

/// Turned up, a look-ahead waits for the graph to wait that long; turned
/// down it's at once, and the patch waits instead.
#[test]
fn a_look_ahead_turned_up_waits_for_the_graph() {
    let (control, mut rig) = rig(vec![turned(50.0)], true);
    let heard = play(&mut rig, 60, |n, rig| match n {
        10 => assert!(control.set("a", "t", "ahead", 90.0)),
        20 => rig.compensate(control.holds_back()),
        40 => assert!(control.set("a", "t", "ahead", 20.0)),
        _ => {}
    });
    is_late(&heard, 0..20, 50);
    // The block moves at once, the rest of the wait crosses over.
    is_late(&heard, 23..40, 90);
    is_late(&heard, 43..60, 90);
    assert_eq!(control.holds_back(), 20);
}

/// Somebody playing live is as late as the patch they play, whatever the
/// others hold back, and it says so itself.
#[test]
fn played_live_a_patch_is_as_late_as_itself() {
    let (control, mut rig) = rig(vec![chain(&[("g", "gain")]), turned(200.0)], false);
    assert_eq!(rig.latency(), 0, "nothing waits for it");
    let heard = play(&mut rig, 60, |n, _| match n {
        20 => assert!(control.play("b")),
        40 => assert!(control.set("b", "t", "ahead", 30.0)),
        _ => {}
    });
    is_late(&heard, 0..20, 0);
    is_late(&heard, 35..40, 200);
    is_late(&heard, 41..60, 30);
    assert_eq!(control.latency(), 30);
}

/// What it says it is now is what was last set, for a second rig to start as.
#[test]
fn it_says_its_patches_as_they_are_now() {
    let (control, _rig) = rig(vec![turned(200.0), chain(&[("g", "gain")])], true);
    assert!(control.set("a", "t", "ahead", 30.0) && control.bypass("b", "g", true) && control.play("b"));
    let now = control.now();
    assert_eq!(now.playing, "b");
    assert_eq!(now.patches[0].1.lanes[0].blocks[0].params["ahead"], 30.0);
    assert!(now.patches[1].1.lanes[0].blocks[0].bypass);
}
