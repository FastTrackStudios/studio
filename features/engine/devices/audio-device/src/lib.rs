//! The audio device contract: open an output (and the inputs beside it) and
//! be called once per block.
//!
//! A device owns the real-time thread that calls the engine (a sound card's
//! callback), or calls it when told to (an offline render). Either way the
//! engine is a [`Callback`]: handed a [`Block`] of the device's clock, how
//! late it was woken, what came in on its inputs during the block (silence
//! for a device with none), and a buffer to fill. The device says what it
//! opened, its inputs' and outputs' latencies ([`Latency`]: what recording
//! compensates) and how many times it glitched in its [`Status`]; its
//! inputs' names in [`AudioDevice::input_names`].
//!
//! Every implementation keeps the promises in `audio-device-conformance`;
//! [`fake::FakeDevice`] is for tests of code that holds a device. Which
//! output to open is [`OutputChoice`], changed by [`OutputAction`].
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod fake;
mod monitor;
mod output;
pub use monitor::{ListenMode, Monitor, MonitorSwitch};

pub use self::output::{InputAccess, OutputAction, OutputChoice, ReferenceMonitor, SYSTEM_DEFAULT, is_the_systems, output_action_schema};

use alloc::{boxed::Box, string::String, vec::Vec};

use audio::AudioBuffer;
use serde::Serialize;
use time::{Block, SampleRate};

/// What the engine does once per block, on the device's real-time thread.
/// Never allocates, locks, waits or logs.
pub trait Callback: Send + 'static {
    /// Fill `out` (at least `block.frames` long, every channel) for `block`.
    /// `input` is what the inputs heard over the same frames ([`Config::inputs`]
    /// channels, at least `block.frames` long; silent where there was none).
    /// `late_nanos` is how much later than due the device woke for it.
    fn block(&mut self, block: &Block, late_nanos: u64, input: &AudioBuffer, out: &mut AudioBuffer);
}

impl<F: FnMut(&Block, u64, &AudioBuffer, &mut AudioBuffer) + Send + 'static> Callback for F {
    fn block(&mut self, block: &Block, late_nanos: u64, input: &AudioBuffer, out: &mut AudioBuffer) {
        self(block, late_nanos, input, out);
    }
}

/// How an output runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Config {
    pub rate: SampleRate,
    /// The longest block the callback is handed. A device whose own buffers
    /// are longer splits them.
    pub block_frames: u32,
    /// Output channels.
    pub channels: u16,
    /// Input channels to open beside the output; 0 for none. A device with
    /// fewer hands the rest over silent.
    pub inputs: u16,
}

/// How late sound is, each way, in frames, as the device reports it: what
/// it hears was sung `input_frames` earlier; what it's handed is heard
/// `output_frames` later. A recording is moved earlier by both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Latency {
    pub input_frames: u32,
    pub output_frames: u32,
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
    /// Its latencies, once open.
    pub latency: Latency,
    /// Input frames that arrived when there was no room for them, or were
    /// missing when a block was due (handed over silent): counted, never
    /// hidden.
    pub input_dropped: u64,
    /// Open, and its device gone from under it (unplugged, or changed so
    /// the stream can't go on): no blocks are asked for until it's opened
    /// again.
    pub lost: bool,
}

/// Why a device couldn't open.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DeviceError {
    #[error("there's no audio output device")]
    NoDevice,
    #[error("there's no audio input device")]
    NoInput,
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

    /// Its input channels' names, in order, once open (`Config::inputs` of
    /// them at most); none for a device without inputs.
    fn input_names(&self) -> Vec<String> {
        Vec::new()
    }
}
