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

use crate::tests::blocks::{ECHO, chain, make, making};

pub const FORMAT: Format = Format {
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
fn play(rig: &mut PatchesProcessor, blocks: u64, before: impl FnMut(u64)) -> Vec<f32> {
    play_input(rig, blocks, |_| 0.5, before)
}

/// As [`play`], the input `level(n)` in block `n`.
fn play_input(rig: &mut PatchesProcessor, blocks: u64, level: impl Fn(u64) -> f32, mut before: impl FnMut(u64)) -> Vec<f32> {
    let mut buffers = Rig::new(rig, &FORMAT);
    let mut heard = Vec::new();
    for n in 0..blocks {
        before(n);
        if let Some(input) = buffers.input::<Audio>(0) {
            for channel in input.channels_mut() {
                channel[..128].fill(level(n));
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

/// A third patch picked while the second is still fading in, and the first
/// again in the middle of its own fade out: no step.
#[test]
fn a_switch_during_a_switch_has_no_step() {
    let (control, mut rig) = rig(vec![("a/1", at(1.0)), ("b/1", at(0.4)), ("c/1", at(0.1))], "a/1");
    let heard = play(&mut rig, 60, |n| match n {
        10 | 21 => assert!(control.play("b/1")),
        11 => assert!(control.play("c/1")),
        20 | 22 => assert!(control.play("a/1")),
        _ => {}
    });
    assert!(largest_step(&heard) < 0.01, "a step of {}", largest_step(&heard));
    assert!((heard[heard.len() - 1] - 0.5).abs() < 1e-6);
}

/// The delay of a patch left repeats what was played in it, after the
/// silence before the repeat and a second switch; and once, not again when
/// it's next picked.
#[test]
fn a_delay_left_repeats_and_is_empty_when_it_is_picked_again() {
    let clean = || chain(&[("m", "mute")]);
    let patches = vec![("a/1", chain(&[("d", "echo")])), ("b/1", clean()), ("c/1", clean())];
    let (control, mut rig) = rig(patches, "a/1");
    let stab = |n| if n < 8 { 0.5 } else { 0.0 };
    let heard = play_input(&mut rig, 1_600, stab, |n| match n {
        20 => assert!(control.play("b/1")),
        40 => assert!(control.play("c/1")),
        1_300 => assert!(control.play("a/1")),
        _ => {}
    });
    let sounds = |from: usize, to: usize| heard[from..to].iter().any(|sample| *sample != 0.0);
    assert!(!sounds(8 * 128, ECHO), "silent until the repeat");
    assert!((heard[ECHO + 500] - 0.5).abs() < 1e-6, "the repeat: {}", heard[ECHO + 500]);
    assert!(!sounds(ECHO + 8 * 128, heard.len()), "and no ghost of it later");
}

/// More patches left than ring on at once: the one over fades out.
#[test]
fn many_patches_left_ringing_end_with_no_step() {
    let drone = || chain(&[("d", "drone")]);
    let ids = ["a", "b", "c", "d", "e"];
    let (control, mut rig) = rig(ids.iter().map(|id| (*id, drone())).collect(), "a");
    let heard = play_input(
        &mut rig,
        2_000,
        |_| 0.0,
        |n| {
            if n % 10 == 0 && (n / 10) < 5 {
                assert!(control.play(ids[(n / 10) as usize]));
            }
        },
    );
    // Each drones at once when it's picked; from then on nothing steps.
    let after = &heard[41 * 128..];
    assert!(largest_step(after) < 0.01, "a step of {}", largest_step(after));
    assert!((heard[60 * 128] - 0.75).abs() < 1e-6, "the one playing and two that ring");
    assert!((heard[heard.len() - 1] - 0.25).abs() < 1e-6, "their tails over, the one playing");
}

/// A patch stopped with sound still in it (one too many ringing) is built
/// again by the control side: the old repeat isn't heard when it's picked.
#[test]
fn a_patch_stopped_while_it_rang_is_made_fresh() {
    let echo = || chain(&[("d", "echo")]);
    let ids = ["a", "b", "c", "d"];
    let (control, mut rig) = rig(ids.iter().map(|id| (*id, echo())).collect(), "a");
    let picked = std::cell::Cell::new(0);
    // Less into the first than into the two after it: it's the one stopped.
    let heard = play_input(
        &mut rig,
        1_200,
        |n| match n {
            0..8 => 0.5,
            12..18 | 22..28 => 0.9,
            _ => 0.0,
        },
        |n| {
            if (10..40).contains(&n) && n % 10 == 0 {
                picked.set(picked.get() + 1);
                assert!(control.play(ids[picked.get()]));
            }
            control.freshen();
            if n == 1_000 {
                assert!(control.play("a"));
            }
        },
    );
    assert_eq!(heard[ECHO + 500], 0.0, "stopped before its repeat");
    assert!((heard[ECHO + 12 * 128 + 500] - 0.9).abs() < 1e-6, "the next rings on");
    assert!(heard[1_000 * 128..].iter().all(|sample| *sample == 0.0), "nothing left in it");
}

/// A block that breaks as it plays (no number any more) is built again: the
/// patch is silent a moment, not till it's switched.
#[test]
fn a_patch_a_block_broke_in_comes_back() {
    let (control, mut rig) = rig(vec![("a/1", chain(&[("f", "fragile")]))], "a/1");
    let heard = play_input(&mut rig, 60, |n| if n == 20 { 1.0 } else { 0.5 }, |_| control.freshen());
    assert!(heard.iter().all(|sample| sample.is_finite()));
    assert!((heard[19 * 128] - 0.5).abs() < 1e-6);
    assert!((heard[heard.len() - 1] - 0.5).abs() < 1e-6, "{}", heard[heard.len() - 1]);
}

/// A block switched off and on: the sound fades past it and back.
#[test]
fn a_bypass_has_no_step() {
    let (control, mut rig) = rig(vec![("a/1", at(0.2))], "a/1");
    let heard = play(&mut rig, 60, |n| match n {
        10 | 31 => assert!(control.bypass("a/1", "g", true)),
        30 => assert!(control.bypass("a/1", "g", false)),
        _ => {}
    });
    assert!(largest_step(&heard) < 0.01, "a step of {}", largest_step(&heard));
    assert!((heard[9 * 128] - 0.1).abs() < 1e-6 && (heard[29 * 128] - 0.5).abs() < 1e-6);
    assert!((heard[heard.len() - 1] - 0.5).abs() < 1e-6, "off");
}

/// A block that never goes quiet (a delay fed back for ever) switched off
/// until it's given up on: on again, it comes up with no step.
#[test]
fn a_block_given_up_on_comes_back_with_no_step() {
    let (control, mut rig) = rig(vec![("a/1", chain(&[("d", "drone")]))], "a/1");
    // 31 s off.
    let on_again = 31 * 48_000 / 128;
    let heard = play_input(
        &mut rig,
        on_again + 20,
        |_| 0.0,
        |n| {
            if n == 10 || n == on_again {
                assert!(control.bypass("a/1", "d", n == 10));
            }
        },
    );
    let back = &heard[on_again as usize * 128 - 128..];
    assert_eq!(back[0], 0.0, "silent while it's off");
    assert!(largest_step(back) < 0.01, "a step of {}", largest_step(back));
    assert!((back[back.len() - 1] - 0.25).abs() < 1e-6, "and on");
}

/// A delay switched off goes on repeating what was played into it, and
/// nothing played after.
#[test]
fn a_delay_switched_off_rings_out() {
    let (control, mut rig) = rig(vec![("a/1", chain(&[("d", "echo")]))], "a/1");
    let stabs = |n| if n < 8 || (20..28).contains(&n) { 0.5 } else { 0.0 };
    let heard = play_input(&mut rig, 400, stabs, |n| {
        if n == 12 {
            assert!(control.bypass("a/1", "d", true));
        }
    });
    assert!((heard[24 * 128] - 0.5).abs() < 1e-6, "the sound past it");
    assert!((heard[ECHO + 500] - 0.5).abs() < 1e-6, "the repeat of what went in");
    assert!(
        heard[ECHO + 20 * 128..].iter().all(|sample| *sample == 0.0),
        "not of what went past"
    );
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

/// A tuner opened well into the song reads the string sounding now, not what
/// was played when nobody was reading.
#[test]
fn a_tuner_opened_late_hears_whats_played_now() {
    let (control, mut rig) = rig(vec![("a/1", at(1.0))], "a/1");
    play_input(
        &mut rig,
        800,
        |n| if n < 780 { 0.5 } else { 0.25 },
        |n| {
            if n == 790 {
                let _ = control.heard();
            }
        },
    );
    let tuned = control.heard();
    assert!(!tuned.is_empty() && tuned.iter().all(|s| *s == 0.25), "{:?}", tuned.first());
}

/// The playing patch rebuilt with another block, swapped in with the
/// fade: no step, the new block answers, the old patch freed on the
/// control side.
#[test]
fn the_playing_patch_rebuilt_is_swapped_in_with_no_step() {
    let (control, mut rig) = rig(vec![("a/1", at(1.0)), ("b/1", at(1.0))], "a/1");
    let heard = play(&mut rig, 1_100, |n| {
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
        turn: None,
    };
    assert!(run(0, None).iter().all(|sample| *sample == 0.0));
    let started = run(1, Some(note(40, 0x90)));
    assert_eq!((started[39], started[40] > 0.0), (0.0, true), "on its frame");
    assert!(run(2, None).iter().all(|sample| *sample > 0.0), "still held");
    assert!(control.bypass("a", "k", true));
    run(3, Some(note(0, 0x80)));
    assert!(control.bypass("a", "k", false));
    // The sound that went past it fades out as it comes back.
    let last = (4..12).map(|n| run(n, None)).last().expect("blocks");
    assert!(last.iter().all(|sample| *sample == 0.0), "let go of");
}

/// A patch's level, its one lane's gain, is heard; so is its mute.
#[test]
fn a_one_lane_patch_plays_at_its_level() {
    for (gain_db, mute, level) in [(0.0, false, 1.0), (-6.0206, false, 0.5), (0.0, true, 0.0)] {
        let mut quiet = chain(&[("g", "gain")]);
        let mut plain = quiet.clone();
        (quiet.lanes[0].gain_db, quiet.lanes[0].mute) = (gain_db, mute);
        plain.lanes[0].gain_db = 0.0;
        let last = |chain| {
            let (_control, mut rig) = rig(vec![("a", chain)], "a");
            let mut buffers = Rig::new(&rig, &FORMAT);
            for n in 0..60 {
                for channel in buffers.input::<Audio>(0).expect("an input").channels_mut() {
                    channel[..128].fill(0.5);
                }
                buffers.run(&mut rig, &Block::new(n * 128, 128, making().rate));
            }
            buffers.output::<Audio>(0).expect("an output").channel(0)[127]
        };
        let (quiet, plain) = (last(quiet), last(plain));
        assert!(plain > 0.1, "{plain}");
        assert!(
            (quiet - level * plain).abs() < 1e-3,
            "{gain_db} dB, mute {mute}: {quiet} of {plain}"
        );
    }
}

/// The pedal and the pitch wheel moved while a block that listens was out of
/// the sound, on another channel than the first: it has them when it's back.
#[test]
fn the_pedal_and_the_wheel_are_where_they_were_left() {
    for back in [false, true] {
        let (control, mut rig) = rig(vec![("a", chain(&[("k", "pedalled")]))], "a");
        assert!(control.bypass("a", "k", true));
        let mut buffers = Rig::new(&rig, &FORMAT);
        let mut run = |n: u64, events: &[[u8; 3]]| {
            for channel in buffers.input::<Audio>(0).expect("an input").channels_mut() {
                channel[..128].fill(0.5);
            }
            let midi = buffers.input::<Midi>(1).expect("the rig takes MIDI");
            midi.clear();
            for bytes in events {
                midi.push(MidiEvent {
                    offset: 0,
                    bytes: *bytes,
                    turn: None,
                });
            }
            buffers.run(&mut rig, &Block::new(n * 128, 128, making().rate));
            buffers.output::<Audio>(0).expect("an output").channel(0)[..128].to_vec()
        };
        (0..40).for_each(|n| drop(run(n, &[])));
        run(40, &[[0xb1, 64, 127], [0xe1, 0, 96]]);
        run(41, if back { &[[0xe1, 0, 64]] } else { &[] });
        assert!(control.bypass("a", "k", false));
        let last = (42..60).map(|n| run(n, &[])).last().expect("blocks");
        assert_eq!(last.iter().all(|sample| *sample > 0.0), !back, "back {back}");
    }
}

/// A chord held while a block that listens was out of the sound is that
/// block's when it comes back; a key let go of meanwhile isn't.
#[test]
fn keys_held_over_a_switch_are_the_next_blocks_too() {
    for let_go in [false, true] {
        let (control, mut rig) = rig(vec![("a", chain(&[("k", "keyed")]))], "a");
        assert!(control.bypass("a", "k", true));
        let mut buffers = Rig::new(&rig, &FORMAT);
        let mut run = |n: u64, status: Option<u8>| {
            for channel in buffers.input::<Audio>(0).expect("an input").channels_mut() {
                channel[..128].fill(0.5);
            }
            let midi = buffers.input::<Midi>(1).expect("the rig takes MIDI");
            midi.clear();
            if let Some(status) = status {
                midi.push(MidiEvent {
                    offset: 0,
                    bytes: [status, 60, 100],
                    turn: None,
                });
            }
            buffers.run(&mut rig, &Block::new(n * 128, 128, making().rate));
            buffers.output::<Audio>(0).expect("an output").channel(0)[..128].to_vec()
        };
        (0..40).for_each(|n| drop(run(n, None)));
        run(40, Some(0x90));
        run(41, let_go.then_some(0x80));
        assert!(control.bypass("a", "k", false));
        let last = (42..60).map(|n| run(n, None)).last().expect("blocks");
        assert_eq!(last.iter().all(|sample| *sample > 0.0), !let_go, "let go {let_go}");
    }
}
