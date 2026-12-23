//! The tail a panel draws: worked out beside the thread that asks, for the
//! newest settings, and only when one that shapes it has moved.

use parameters::ParameterId;
use reverb::{AlgorithmType, id};
use time::SampleRate;

use crate::{Reverb, ReverbController, Values, chain, tails::Asked};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;

fn at(name: &str) -> usize {
    reverb::position(name).expect("a reverb parameter")
}

fn set(controller: &ReverbController, name: &str, plain: f64) {
    let value = reverb::parameters()[at(name)].normalize(plain);
    controller.set(&ParameterId::name(name), value).expect("a reverb parameter");
}

/// The tail's length as its feeds have it now, s.
fn told(controller: &ReverbController) -> Option<f64> {
    controller
        .feeds(0.02)
        .into_iter()
        .find(|(name, _)| name == "tail_seconds")
        .map(|(_, seconds)| seconds[0])
}

fn wait(controller: &ReverbController) {
    controller.tails.lock().clone().wait();
}

#[test]
fn a_reader_is_told_the_last_tail_until_the_newest_is_ready() {
    let (controller, _reverb) = Reverb::new(RATE, FRAMES);
    assert_eq!(told(&controller), None, "none worked out yet");
    wait(&controller);
    let first = told(&controller).expect("worked out");
    // A drag: every step asks, only the newest is owed.
    for step in 0..20 {
        set(&controller, id::DECAY, 0.5 + 0.02 * f64::from(step));
        assert!(told(&controller).is_some(), "it never goes away");
    }
    wait(&controller);
    let last = told(&controller).expect("worked out");
    assert!(last > first, "{last} s, was {first}");
    assert!((last - f64::from(controller.tail().overall)).abs() < 1e-9, "the last step's");
    assert!(!controller.tails.lock().is_working(), "nothing more to do");
}

#[test]
fn a_control_that_doesnt_shape_the_tail_asks_for_nothing() {
    let (controller, _reverb) = Reverb::new(RATE, FRAMES);
    let _ = told(&controller);
    wait(&controller);
    let before = told(&controller);
    for (name, value) in [
        (id::MIX, 0.9),
        (id::WIDTH, 0.2),
        (id::PREDELAY, 80.0),
        ("pgain_1", 6.0),
        (id::DUCK, 0.5),
    ] {
        set(&controller, name, value);
        assert_eq!(told(&controller), before);
        assert!(!controller.tails.lock().is_working(), "{name}");
    }
    let format = (RATE, FRAMES);
    let mut values = Values::default();
    assert_eq!(
        Asked::new(&values, Some(120.0), format),
        Asked::new(&values, Some(60.0), format),
        "the decay isn't synced"
    );
    values.0[at(id::DECAY_MODE)] = 2.0;
    assert_ne!(Asked::new(&values, Some(120.0), format), Asked::new(&values, Some(60.0), format));
}

/// What [`Asked`] leaves out really shapes no tail: one profile of every
/// algorithm, the lot of them moved.
#[test]
fn what_is_left_out_shapes_no_algorithms_tail() {
    let mut seen: Vec<AlgorithmType> = Vec::new();
    for (n, profile) in reverb::profiles::PROFILES.iter().enumerate() {
        if seen.contains(&profile.algorithm) {
            continue;
        }
        seen.push(profile.algorithm);
        let mut values = Values::default();
        values.0[at(id::PROFILE)] = n as f64;
        let mut moved = values;
        for (at, parameter) in reverb::parameters().iter().enumerate() {
            let mut one = values;
            let far = |to: f64| (to - values.0[at]).abs();
            one.0[at] = if far(parameter.min) > far(parameter.max) {
                parameter.min
            } else {
                parameter.max
            };
            if Asked::new(&one, None, (RATE, FRAMES)) == Asked::new(&values, None, (RATE, FRAMES)) {
                moved.0[at] = one.0[at];
            }
        }
        assert_ne!(moved, values);
        assert_eq!(
            chain(&moved, RATE, FRAMES).tail(),
            chain(&values, RATE, FRAMES).tail(),
            "{}",
            profile.id
        );
    }
}
