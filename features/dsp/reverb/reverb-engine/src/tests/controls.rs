//! The parameters added after the plug-in's own: each starts at what the
//! reverb did without it, and each is heard.

use architect::rt::allocator_calls;
use audio::Audio;
use dsp_core::audio::Processor as _;
use parameters::{Normalized, ParameterId};
use processor::{Format, Rig};
use reverb::{FIRST_PARAMETER_COUNT, PARAMETER_COUNT, id};
use time::{Block, SampleRate};

use crate::{Reverb, Values, chain, rebuilds};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 512;

fn set(values: &mut Values, id: &str, value: f64) {
    values.0[reverb::position(id).expect("a reverb parameter")] = value;
}

/// Half a second of bursts through the chain `values` make.
fn play(values: &Values) -> Vec<f64> {
    let mut chain = chain(values, RATE, FRAMES);
    let mut left: Vec<f64> = (0..24_000)
        .map(|n| {
            if n % 12_000 < 2_000 {
                (f64::from(n) * 0.7).sin() * 0.5
            } else {
                0.0
            }
        })
        .collect();
    let mut right: Vec<f64> = left.iter().map(|x| x * 0.3).collect();
    for (l, r) in left.chunks_mut(512).zip(right.chunks_mut(512)) {
        chain.process(l, r);
    }
    left.extend(right);
    left
}

/// A decay band and two post bands at work, so their switches have
/// something to switch.
fn at_work() -> Values {
    let mut values = Values::default();
    for band in 1..=reverb::DECAY_BANDS {
        set(&mut values, &format!("drate_{band}"), 6.0);
    }
    for band in 1..=reverb::POST_EQ_BANDS {
        // A low cut: what a slope is for.
        set(&mut values, &format!("pshape_{band}"), 3.0);
    }
    // Shorter than the silence between the bursts.
    set(&mut values, id::GATE_HOLD, 50.0);
    values
}

#[test]
fn every_added_parameter_is_heard() {
    let base = at_work();
    let mut gated = base;
    set(&mut gated, id::GATE, 1.0);
    let mut synced = gated;
    set(&mut synced, id::GATE_SYNC, 1.0);
    let parameters = reverb::parameters();
    for (at, parameter) in parameters.iter().enumerate().skip(FIRST_PARAMETER_COUNT) {
        let from = match &parameter.id {
            ParameterId::Name(id) if id == id::GATE_HOLD => gated,
            // With no tempo a synced hold plays its free time.
            ParameterId::Name(id) if id == id::GATE_SYNC || id == id::GATE_NOTE => continue,
            _ => base,
        };
        let mut moved = from;
        moved.0[at] = if from.0[at] == parameter.min {
            parameter.max
        } else {
            parameter.min
        };
        assert!(play(&from) != play(&moved), "{:?} changes nothing", parameter.id);
    }
}

#[test]
fn a_session_saved_before_them_has_them_at_what_it_played() {
    // A slot keeps what was set, by number: here every number there was.
    let (controller, _reverb) = Reverb::new(RATE, FRAMES);
    let mut saved = at_work();
    set(&mut saved, id::DECAY, 0.7);
    let parameters = reverb::parameters();
    controller
        .set_all(
            (0_u32..)
                .zip(&parameters)
                .take(FIRST_PARAMETER_COUNT)
                .map(|(n, p)| (n, p.normalize(saved.0[n as usize]))),
        )
        .expect("no new chain");
    let loaded = controller.values();
    for (at, parameter) in parameters.iter().enumerate().skip(FIRST_PARAMETER_COUNT) {
        assert_eq!(loaded.0[at], parameter.default, "{:?}", parameter.id);
    }
    assert_eq!(parameters.len(), PARAMETER_COUNT);
}

#[test]
fn moving_them_while_it_plays_allocates_nothing() {
    let format = Format {
        max_frames: FRAMES,
        channels: 2,
        events: 8,
    };
    for profile in 0..reverb::profiles::PROFILES.len() {
        let mut values = at_work();
        values.0[0] = profile as f64;
        let (controller, mut reverb) = Reverb::with_values(values, RATE, FRAMES);
        let mut rig = Rig::new(&reverb, &format);
        let mut block = Block::new(0, FRAMES, RATE);
        for (at, parameter) in reverb::parameters().iter().enumerate().skip(FIRST_PARAMETER_COUNT) {
            let mut moved = controller.values();
            moved.0[at] = parameter.max;
            if rebuilds(&controller.values(), &moved) {
                // A new chain, made on this side.
                continue;
            }
            for value in [1.0, 0.0] {
                controller.set_index(at as u32, Normalized::new(value)).expect("no new chain");
                rig.clear_inputs(FRAMES);
                if let Some(sound) = rig.input::<Audio>(0) {
                    sound.channel_mut(0)[7] = 0.5;
                }
                let ((), calls) = allocator_calls(|| rig.run(&mut reverb, &block));
                assert_eq!(calls, 0, "{:?} on profile {profile}", parameter.id);
                block = block.next();
            }
            controller
                .set_index(at as u32, parameter.normalize(parameter.default))
                .expect("no new chain");
        }
    }
}
