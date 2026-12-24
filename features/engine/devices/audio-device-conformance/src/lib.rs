//! What every [`AudioDevice`] promises. Each implementation runs these with
//! `audio_device_conformance::suite!(<make one>, <run it for n frames>)` in
//! a test: an offline device renders the frames, a fake runs them. One that
//! can't run in a test (the sound card) still names the suite, with
//! `ignore = "why",` first, so the skip is visible.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering::Relaxed},
};

use audio_device::{AudioDevice, Config, DeviceError};
use time::SampleRate;

/// The config every promise opens with: blocks of at most 100 frames.
pub const CONFIG: Config = Config {
    rate: SampleRate::constant(48_000),
    block_frames: 100,
    channels: 2,
    inputs: 2,
};

/// What the callback saw, counted without locks.
#[derive(Default)]
struct Seen {
    blocks: AtomicU64,
    frames: AtomicU64,
    /// Blocks that didn't start where the last one ended, were longer
    /// than the config says, had the wrong rate, or a short buffer.
    wrong: AtomicU64,
}

/// It opens once; then running 1,050 frames calls back with consecutive
/// blocks of at most `CONFIG.block_frames`, at its rate, each with an
/// output buffer of every channel and an input buffer of every input
/// channel at least that long; and its status says what it opened and
/// counts the frames.
pub fn it_opens_once_and_calls_back_block_after_block<D: AudioDevice>(new: impl Fn() -> D, mut run: impl FnMut(&mut D, u64)) {
    let mut device = new();
    let seen = Arc::new(Seen::default());
    let counted = seen.clone();
    let callback = move |block: &time::Block, _: u64, input: &audio::AudioBuffer, out: &mut audio::AudioBuffer| {
        let ok = block.start == counted.frames.load(Relaxed)
            && (1..=CONFIG.block_frames).contains(&block.frames)
            && block.rate == CONFIG.rate
            && out.channels() == usize::from(CONFIG.channels)
            && out.frames() >= block.frames as usize
            && input.channels() == usize::from(CONFIG.inputs)
            && input.frames() >= block.frames as usize;
        counted.wrong.fetch_add(u64::from(!ok), Relaxed);
        counted.blocks.fetch_add(1, Relaxed);
        counted.frames.fetch_add(u64::from(block.frames), Relaxed);
    };
    assert_eq!(device.status().config, None, "a device opens nothing until asked");
    device
        .open(CONFIG, Box::new(callback))
        .expect("the device opens the conformance config");
    assert_eq!(
        device.open(
            CONFIG,
            Box::new(|_: &time::Block, _: u64, _: &audio::AudioBuffer, _: &mut audio::AudioBuffer| {})
        ),
        Err(DeviceError::AlreadyOpen)
    );

    run(&mut device, 1_050);

    assert_eq!(
        seen.wrong.load(Relaxed),
        0,
        "every block follows the last, at the rate, no longer than configured"
    );
    assert!(seen.frames.load(Relaxed) >= 1_050, "it ran the frames asked for");
    assert!(seen.blocks.load(Relaxed) >= 11, "in blocks of at most 100 frames");
    let status = device.status();
    assert_eq!(status.config, Some(CONFIG), "the status says what it opened");
    assert_eq!(
        status.frames,
        seen.frames.load(Relaxed),
        "the status counts the frames the callback was asked for"
    );
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it a way to make one and a way to run it for some
/// frames; `ignore = "why",` first for a device no test can open.
#[macro_export]
macro_rules! suite {
    (ignore = $why:literal, $new:expr, $run:expr) => {
        $crate::suite!(@tests #[ignore = $why], $new, $run);
    };
    ($new:expr, $run:expr) => {
        $crate::suite!(@tests, $new, $run);
    };
    (@tests $(#[$attr:meta])?, $new:expr, $run:expr) => {
        /// The audio device's promises (`audio-device-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            $(#[$attr])?
            fn it_opens_once_and_calls_back_block_after_block() {
                $crate::it_opens_once_and_calls_back_block_after_block($new, $run);
            }
        }
    };
}

#[cfg(test)]
mod tests;
