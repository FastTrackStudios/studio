//! The audio device's promises, kept in real time: each run waits until the
//! clock has played the frames asked for, then stops the clock, so what the
//! status says can't move on under the check. And what it's handed is
//! heard: frames counted as time passes, the loudest sample kept.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
};

use audio_device::AudioDevice;
use null_device::NullDevice;

/// Wait until the device has played `frames` more, then stop its clock.
/// The clock runs at its rate whatever the test does, so this yields to it
/// rather than sleeping a guessed time.
fn run(device: &mut NullDevice, frames: u64) {
    let until = device.heard().frames() + frames;
    while device.heard().frames() < until {
        std::thread::yield_now();
    }
    device.stop();
}

audio_device_conformance::suite!(NullDevice::new, run);

#[test]
fn what_it_is_handed_is_heard_and_its_clock_follows_time() {
    let mut device = NullDevice::new();
    let called = Arc::new(AtomicBool::new(false));
    let seen = called.clone();
    let config = audio_device::Config {
        rate: time::SampleRate::new(48_000).expect("a rate"),
        block_frames: 256,
        channels: 2,
        inputs: 0,
    };
    let began = std::time::Instant::now();
    device
        .open(
            config,
            Box::new(
                move |_: &time::Block, _: u64, _: &audio::AudioBuffer, out: &mut audio::AudioBuffer| {
                    seen.store(true, Relaxed);
                    out.channel_mut(1).fill(0.5);
                    out.channel_mut(0).fill(-0.25);
                },
            ),
        )
        .expect("it opens");
    run(&mut device, 4_800);
    let took = began.elapsed();
    assert!(called.load(Relaxed));
    assert_eq!(device.heard().loudest(), 0.5, "the loudest sample, either sign, any channel");
    assert!(
        took >= std::time::Duration::from_millis(90),
        "a tenth of a second of frames took a tenth of a second ({took:?})"
    );
    assert_eq!(device.status().frames, device.heard().frames());
    assert_eq!(device.name(), "null");
}
