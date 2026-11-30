//! The audio device contract: open an output and be called once per block.
//!
//! A device owns the real-time thread that calls the engine (a sound card's
//! callback), or calls it when told to (an offline render). Either way the
//! engine is a [`Callback`]: handed a [`Block`] of the device's clock, how
//! late it was woken, and a buffer to fill. The device says what it opened
//! and how many times it glitched in its [`Status`].
//!
//! Every implementation keeps the promises in `audio-device-conformance`;
//! [`fake::FakeDevice`] is for tests of code that holds a device. Which
//! output to open is [`OutputChoice`], changed by [`OutputAction`].
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod fake;
mod output;

pub use self::output::{OutputAction, OutputChoice, output_action_schema};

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
