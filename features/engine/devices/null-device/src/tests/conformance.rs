//! The audio device's promises, kept in real time: each run waits until the
//! clock has played the frames asked for, then stops the clock, so what the
//! status says can't move on under the check. And what it's handed is
//! heard: frames counted as time passes, the loudest sample kept.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
};

use crate::NullDevice;
use audio_device::AudioDevice;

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

/// Old Studio's `null_output.rs`, the gate's "null device 2 s, no xruns":
/// two seconds of blocks are asked for as time passes, not as fast as the
/// engine could fill them, and none comes late. The clock is real time, so
/// the test waits the time it measures (sleeping until it's due, not
/// spinning a core the clock thread needs).
#[test]
fn it_asks_for_blocks_at_real_time_not_as_fast_as_it_can() {
    let config = audio_device::Config {
        rate: time::SampleRate::new(48_000).expect("a rate"),
        block_frames: 256,
        channels: 2,
        inputs: 0,
    };
    let mut device = NullDevice::new();
    let began = std::time::Instant::now();
    device
        .open(
            config,
            Box::new(|_: &time::Block, _: u64, _: &audio::AudioBuffer, out: &mut audio::AudioBuffer| {
                out.channel_mut(0).fill(0.1);
            }),
        )
        .expect("it opens");
    let two_seconds = 96_000;
    while device.heard().frames() < two_seconds {
        let due = std::time::Duration::from_secs_f64((two_seconds - device.heard().frames()) as f64 / 48_000.0);
        std::thread::sleep(due.max(std::time::Duration::from_millis(1)));
    }
    let took = began.elapsed();
    device.stop();
    let status = device.status();
    assert!(
        took >= std::time::Duration::from_millis(1_990),
        "two seconds of frames took {took:?}: real time, not as fast as it can"
    );
    assert!(took < std::time::Duration::from_millis(2_500), "and not much longer: {took:?}");
    // Real-time, the clock owes no late block. At normal priority (a CI
    // container refuses SCHED_FIFO) a sleep on a busy machine can overrun
    // a block now and then, which isn't the clock's doing; a clock that
    // drifted or ran late as a rule would still be caught (on main's busy
    // Linux runner: 1 and 4 late of 375).
    let blocks = 96_000 / 256;
    match device.heard().granted() {
        Some(granted) if granted.is_realtime() => {
            assert_eq!(status.xruns, 0, "no block came more than a block late in two seconds ({granted})")
        }
        granted => assert!(
            status.xruns * 20 < blocks,
            "{} of {blocks} blocks more than a block late, at {granted:?}",
            status.xruns
        ),
    }
    assert!(status.frames >= two_seconds);
}

/// Its tape holds what each block was handed, at its frame, per channel,
/// and stops at its length: a ramp numbered by frame comes back as played.
#[test]
fn its_tape_keeps_what_it_played_frame_by_frame_up_to_its_length() {
    let config = audio_device::Config {
        rate: time::SampleRate::new(48_000).expect("a rate"),
        block_frames: 128,
        channels: 2,
        inputs: 0,
    };
    let mut device = NullDevice::new().with_tape(1_000);
    device
        .open(
            config,
            Box::new(
                move |block: &time::Block, _: u64, _: &audio::AudioBuffer, out: &mut audio::AudioBuffer| {
                    let first = block.start as f32;
                    for (n, sample) in out.channel_mut(0).iter_mut().enumerate() {
                        *sample = first + n as f32;
                    }
                    for (n, sample) in out.channel_mut(1).iter_mut().enumerate() {
                        *sample = -(first + n as f32);
                    }
                },
            ),
        )
        .expect("it opens");
    run(&mut device, 1_200);
    let (channels, tape) = device.heard().tape().expect("a tape");
    assert_eq!(channels, 2);
    assert_eq!(tape.len(), 2_000, "its length, though it played more");
    for (frame, pair) in tape.chunks_exact(2).enumerate() {
        assert_eq!(pair, [frame as f32, -(frame as f32)], "frame {frame}");
    }
    assert!(NullDevice::new().heard().tape().is_none(), "no tape unless asked");
}

/// A block the thread is off its core for takes time and no work: what
/// tells a slow engine from a busy computer.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_blocks_work_is_what_it_computes_not_what_it_waits() {
    let heard = |callback: fn()| {
        let config = audio_device::Config {
            rate: time::SampleRate::new(48_000).expect("a rate"),
            block_frames: 256,
            channels: 2,
            inputs: 0,
        };
        let mut device = NullDevice::new();
        device
            .open(
                config,
                Box::new(move |_: &time::Block, _: u64, _: &audio::AudioBuffer, _: &mut audio::AudioBuffer| callback()),
            )
            .expect("it opens");
        run(&mut device, 256 * 20);
        let heard = device.heard();
        (heard.times().summary().p50_ns, heard.work().summary().p50_ns)
    };
    const MS: u64 = 1_000_000;
    let (took, work) = heard(|| std::thread::sleep(std::time::Duration::from_millis(2)));
    assert!(took >= 2 * MS && work < MS, "asleep: {took} ns, {work} ns of work");
    let (_, work) = heard(|| {
        let from = realtime_thread::cpu_time().expect("the system says");
        while realtime_thread::cpu_time().expect("the system says") - from < std::time::Duration::from_millis(2) {}
    });
    assert!(work >= 2 * MS, "computing: {work} ns of work");
}
