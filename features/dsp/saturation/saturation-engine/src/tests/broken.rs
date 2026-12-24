//! One broken sample (not a number, infinite, or as large as an `f32`
//! goes) at the saturator's sound or key: it plays on soon after, without
//! and with bands and with their feedback up.

use crate::{Saturation, SaturationController};
use audio::Audio;
use dsp_core::golden::{FRAMES, stopped_by_a_broken_sample};
use parameters::ParameterId;
use processor::{Format, Rig};
use saturation::profiles::PROFILES;
use time::{Block, SampleRate};

fn set(controller: &SaturationController, name: &str, value: f64) {
    let all = saturation::parameters();
    let parameter = all
        .iter()
        .find(|p| p.id == ParameterId::name(name))
        .unwrap_or_else(|| panic!("no parameter {name}"));
    controller
        .set(&parameter.id, parameter.normalize(value))
        .expect("a saturation parameter");
}

/// The saturator's inputs a broken sample goes to: its sound, and its key.
const SOUND: usize = 0;
const KEY: usize = 3;

/// The saturator with `settings`, given each block at `input`, and at its
/// other one with nothing broken in it.
fn saturator(settings: &[(&str, f64)], input: usize) -> impl FnMut(&[f32]) -> Vec<f32> + use<> {
    let frames = FRAMES as u32;
    let rate = SampleRate::constant(48_000);
    let (controller, mut saturation) = Saturation::new(rate, frames);
    for (name, value) in settings {
        set(&controller, name, *value);
    }
    let mut rig = Rig::new(
        &saturation,
        &Format {
            max_frames: frames,
            channels: 2,
            events: 8,
        },
    );
    let mut block = Block::new(0, frames, rate);
    move |sound| {
        rig.clear_inputs(frames);
        for port in [SOUND, KEY] {
            for channel in rig.input::<Audio>(port).expect("an audio input").channels_mut() {
                channel.copy_from_slice(sound);
                if port != input {
                    channel
                        .iter_mut()
                        .filter(|sample| dsp_core::playable(**sample) != **sample)
                        .for_each(|sample| *sample = 0.0);
                }
            }
        }
        rig.run(&mut saturation, &block);
        block = block.next();
        rig.output::<Audio>(0)
            .expect("a sound out")
            .iter_channels()
            .flatten()
            .copied()
            .collect()
    }
}

fn assert_plays_on(settings: &[(&str, f64)]) {
    for (name, input) in [("sound", SOUND), ("key", KEY)] {
        let stopped = stopped_by_a_broken_sample(|| saturator(settings, input), 0.25);
        assert!(stopped.is_empty(), "{settings:?} stopped by {stopped:?} in its {name}");
    }
}

const THREE_BANDS: [(&str, f64); 2] = [("mb_enabled", 1.0), ("mb_band_count", 3.0)];

#[test]
fn every_profile_plays_on_after_a_broken_sample() {
    for n in 0..PROFILES.len() {
        assert_plays_on(&[(saturation::id::PROFILE, n as f64)]);
    }
}

#[test]
fn it_plays_on_with_bands() {
    assert_plays_on(&THREE_BANDS);
}

#[test]
fn it_plays_on_with_bands_and_their_feedback_up() {
    let feedback = [("mb_feedback_1", 0.9), ("mb_feedback_2", 0.9), ("mb_feedback_3", 0.9)];
    assert_plays_on(&[&THREE_BANDS[..], &feedback].concat());
}

#[test]
fn it_plays_on_after_a_broken_sample_in_the_key_that_moves_it() {
    // An envelope follower (2) on the key (8) turns the output (3) up.
    let follows_the_key = [
        ("mod_kind_1", 2.0),
        ("mod_mode_1", 8.0),
        ("mod_target_1", 3.0),
        ("mod_depth_1", 1.0),
    ];
    assert_plays_on(&[&THREE_BANDS[..], &follows_the_key].concat());
}
