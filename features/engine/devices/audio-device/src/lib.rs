//! The audio device contract: open an output and be called once per block.
//!
//! A device owns the real-time thread that calls the engine (a sound card's
//! callback), or calls it when told to (an offline render). Either way the
//! engine is a [`Callback`]: handed a [`Block`] of the device's clock, how
//! late it was woken, and a buffer to fill. The device says what it opened
//! and how many times it glitched in its [`Status`].
//!
//! Every implementation keeps the promises in [`conformance`];
//! [`fake::FakeDevice`] is for tests of code that holds a device.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod fake;

use alloc::{boxed::Box, string::String};

use audio::AudioBuffer;
use serde::Serialize;
use time::{Block, SampleRate};

/// What the engine does once per block, on the device's real-time thread.
/// Never allocates, locks, waits or logs.
pub trait Callback: Send + 'static {
    /// Fill `out` (at least `block.frames` long, every channel) for `block`.
    /// `late_nanos` is how much later than due the device woke for it.
    fn block(&mut self, block: &Block, late_nanos: u64, out: &mut AudioBuffer);
}

impl<F: FnMut(&Block, u64, &mut AudioBuffer) + Send + 'static> Callback for F {
    fn block(&mut self, block: &Block, late_nanos: u64, out: &mut AudioBuffer) {
        self(block, late_nanos, out);
    }
}

/// How an output runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Config {
    pub rate: SampleRate,
    /// The longest block the callback is handed. A device whose own buffers
    /// are longer splits them.
    pub block_frames: u32,
    pub channels: u16,
}

/// What a device is doing: Device state, read by anyone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Status {
    /// What it opened, once it has.
    pub config: Option<Config>,
    /// Frames it has asked the callback for: its clock.
    pub frames: u64,
    /// Glitches: buffers it couldn't fill in time, or errors its driver
    /// reported while running.
    pub xruns: u64,
}

/// Why a device couldn't open.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DeviceError {
    #[error("there's no audio output device")]
    NoDevice,
    #[error("the device is already open")]
    AlreadyOpen,
    #[error("the device can't play {channels} channels at {hz} Hz")]
    Unsupported { hz: u32, channels: u16 },
    #[error("the device isn't open")]
    NotOpen,
    #[error("the audio driver said: {0}")]
    Driver(String),
}

/// An output that calls the engine once per block.
pub trait AudioDevice: Send {
    /// What it's called, for status and logs.
    fn name(&self) -> String;

    /// Open the output with `config` and call `callback` once per block from
    /// then on. Refused if it's already open or can't run `config`.
    fn open(&mut self, config: Config, callback: Box<dyn Callback>) -> Result<(), DeviceError>;

    fn status(&self) -> Status;
}

/// What every [`AudioDevice`] promises. Each implementation's tests run
/// these with a way to make it run `frames` frames (an offline device
/// renders them; a fake runs them).
pub mod conformance {
    use alloc::{boxed::Box, sync::Arc};
    use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use time::SampleRate;

    use super::{AudioDevice, Config, DeviceError};

    /// The config every promise opens with: blocks of at most 100 frames.
    pub const CONFIG: Config = Config {
        rate: SampleRate::constant(48_000),
        block_frames: 100,
        channels: 2,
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

    /// Panics, naming the broken promise, if the device doesn't keep them:
    /// it opens once; then running 1,050 frames calls back with consecutive
    /// blocks of at most `CONFIG.block_frames`, at its rate, each with a
    /// buffer of every channel at least that long; and its status says what
    /// it opened and counts the frames.
    pub fn device<D: AudioDevice>(device: &mut D, mut run: impl FnMut(&mut D, u64)) {
        let seen = Arc::new(Seen::default());
        let counted = seen.clone();
        let callback = move |block: &time::Block, _: u64, out: &mut audio::AudioBuffer| {
            let ok = block.start == counted.frames.load(Relaxed)
                && (1..=CONFIG.block_frames).contains(&block.frames)
                && block.rate == CONFIG.rate
                && out.channels() == usize::from(CONFIG.channels)
                && out.frames() >= block.frames as usize;
            counted.wrong.fetch_add(u64::from(!ok), Relaxed);
            counted.blocks.fetch_add(1, Relaxed);
            counted.frames.fetch_add(u64::from(block.frames), Relaxed);
        };
        assert_eq!(device.status().config, None, "a device opens nothing until asked");
        device
            .open(CONFIG, Box::new(callback))
            .expect("the device opens the conformance config");
        assert_eq!(
            device.open(CONFIG, Box::new(|_: &time::Block, _: u64, _: &mut audio::AudioBuffer| {})),
            Err(DeviceError::AlreadyOpen)
        );

        run(device, 1_050);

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
}
