//! Signal's rig after the sampler: patches built from Signal's own data,
//! one playing; a switch fades the patch left out under the new one over
//! Signal's fade, a jump (a seek) doesn't; the timeline's switches are found
//! by frame.

use signal::{Block, Chain, Patches};

use crate::rig::{Rig, program_at};

const RATE: f32 = 48_000.0;
const BLOCK: usize = 256;

/// A patch that is one gain block at `db`.
fn gain(name: &str, db: f32) -> (String, Chain) {
    (
        name.into(),
        Chain::serial(name, vec![Block::signal("gain", "gain").param("gain", db)]),
    )
}

fn rig() -> Rig {
    let patches = Patches {
        patches: vec![gain("clean", 0.0), gain("quiet", -20.0)],
        playing: "clean".into(),
    };
    Rig::build(&patches, RATE, BLOCK).expect("gain blocks run anywhere")
}

/// `blocks` blocks of a steady 0.5 through `rig`; the left channel.
fn run(rig: &mut Rig, blocks: usize, mut each: impl FnMut(&mut Rig, usize)) -> Vec<f32> {
    let mut heard = Vec::new();
    for n in 0..blocks {
        each(rig, n);
        let (mut left, mut right) = (vec![0.5f32; BLOCK], vec![0.5f32; BLOCK]);
        rig.process(&mut left, &mut right);
        heard.extend(left);
    }
    heard
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn a_switch_fades_the_patch_left_out_over_signals_fade_and_a_jump_doesnt() {
    let quiet = 0.5 * 10f32.powf(-20.0 / 20.0);
    let mut switched = rig();
    assert_eq!((switched.len(), switched.playing(), switched.patch_of_program(9)), (2, 0, 1));
    let heard = run(&mut switched, 8, |rig, n| {
        if n == 2 {
            rig.switch(1);
        }
    });
    let at = 2 * BLOCK;
    let fade = (signal::FADE_MS * f64::from(RATE) / 1000.0).round() as usize;
    assert!(close(heard[at - 1], 0.5), "the first patch until the switch: {}", heard[at - 1]);
    let mid = heard[at + fade / 2];
    assert!(mid < 0.5 && mid > quiet, "between the two halfway through the fade: {mid}");
    assert!(close(heard[at + fade + 1], quiet), "the second after it: {}", heard[at + fade + 1]);

    let mut jumped = rig();
    let heard = run(&mut jumped, 4, |rig, n| {
        if n == 2 {
            rig.jump_to(1);
        }
    });
    assert!(close(heard[2 * BLOCK], quiet), "a jump is at once: {}", heard[2 * BLOCK]);
}

#[test]
fn the_program_in_force_is_the_last_switch_at_or_before_a_frame() {
    let switches = [(1_000, 2), (5_000, 0)];
    assert_eq!(program_at(&switches, 999), None);
    assert_eq!(program_at(&switches, 1_000), Some(2));
    assert_eq!(program_at(&switches, 4_999), Some(2));
    assert_eq!(program_at(&switches, 9_000), Some(0));
}
