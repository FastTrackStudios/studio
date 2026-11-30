//! The video device contract: a capture source (a camera, a capture card, a
//! screen) opened in one of its formats, calling back once per frame.
//!
//! Shaped like `audio-device`: a device lists what it can open, opens one
//! thing with a format and a [`FrameCallback`], and says what it opened and
//! what it lost in its [`Status`]. Unlike a sound card, capture sources come
//! and go while the engine runs (a camera unplugged), so [`sources`] is asked
//! again whenever someone wants to know, and a source that goes away while
//! open closes it and is counted in [`Status::lost`].
//!
//! A frame arrives stamped with the **device's** clock ([`CapturedFrame::
//! captured_nanos`]), not the engine's: lining it up with the audio is the
//! recording's job (`video_item::recording::ClockAlignment`).
//!
//! Every implementation keeps the promises in `video-device-conformance`;
//! [`fake::FakeVideoDevice`] is for tests of code that holds a device.
//!
//! **Not here:** the capture itself (an implementation per platform:
//! V4L2, AVFoundation, Media Foundation), audio that arrives with the
//! picture (an HDMI card's sound is an audio device), and controls (focus,
//! exposure, white balance).
//!
//! [`sources`]: VideoDevice::sources
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod fake;

use alloc::{boxed::Box, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Frames per second as a fraction, so 29.97 is exactly `30000 / 1001`.
/// (It belongs in `foundation/video` once that's edited; it's here, the
/// lowest of the video crates, until then.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct FrameRate {
    /// Frames …
    pub frames: u32,
    /// … per this many seconds.
    pub per: u32,
}

/// How close to a frame's start a time must be to count as on it: a
/// millionth of a frame, far below anything a person or an `f64` second
/// position can tell apart, far above the rounding in `n / rate * rate`.
pub const ON_A_FRAME: f64 = 1e-6;

impl FrameRate {
    pub const FILM: FrameRate = FrameRate::new(24, 1);
    pub const PAL: FrameRate = FrameRate::new(25, 1);
    /// 29.97.
    pub const NTSC: FrameRate = FrameRate::new(30_000, 1_001);
    pub const THIRTY: FrameRate = FrameRate::new(30, 1);
    pub const FIFTY: FrameRate = FrameRate::new(50, 1);
    /// 59.94.
    pub const NTSC_SIXTY: FrameRate = FrameRate::new(60_000, 1_001);
    pub const SIXTY: FrameRate = FrameRate::new(60, 1);

    pub const fn new(frames: u32, per: u32) -> FrameRate {
        FrameRate { frames, per }
    }

    /// Neither part zero, and no faster than 1,000 frames a second.
    pub const fn is_valid(self) -> bool {
        self.frames > 0 && self.per > 0 && self.frames / self.per <= 1_000
    }

    /// Frames a second, as a number.
    pub fn fps(self) -> f64 {
        f64::from(self.frames) / f64::from(self.per)
    }

    /// When frame `n` starts, in seconds.
    pub fn seconds(self, n: i64) -> f64 {
        n as f64 * f64::from(self.per) / f64::from(self.frames)
    }

    /// When frame `n` starts, in nanoseconds, exactly.
    pub const fn nanos(self, n: u64) -> u64 {
        (n as u128 * self.per as u128 * 1_000_000_000 / self.frames as u128) as u64
    }

    /// The frame showing at `seconds`: the last one to have started, a time
    /// within [`ON_A_FRAME`] of a frame's start counting as that frame.
    pub fn frame_at(self, seconds: f64) -> i64 {
        floor(self.frames_in(seconds) + ON_A_FRAME) as i64
    }

    /// `seconds` in frames, not rounded.
    pub fn frames_in(self, seconds: f64) -> f64 {
        seconds * f64::from(self.frames) / f64::from(self.per)
    }

    /// Whether `seconds` is (within [`ON_A_FRAME`]) the start of a frame.
    pub fn is_on_a_frame(self, seconds: f64) -> bool {
        let frames = self.frames_in(seconds);
        (frames - round(frames)).abs() <= ON_A_FRAME
    }

    /// The frames counted in a second of timecode: 30 at 29.97 (counted
    /// without dropping), 24 at 23.976.
    pub fn timecode_base(self) -> u32 {
        round(self.fps()) as u32
    }
}

/// `f64::floor` without `std`, for the frame numbers a timeline holds.
pub fn floor(x: f64) -> f64 {
    let whole = x as i64 as f64;
    if whole > x { whole - 1.0 } else { whole }
}

/// `f64::round` without `std`: halves away from zero don't arise here.
pub fn round(x: f64) -> f64 {
    floor(x + 0.5)
}

/// How a frame's pixels are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PixelFormat {
    /// Four bytes a pixel: red, green, blue, alpha.
    Rgba8,
    /// Four bytes a pixel: blue, green, red, alpha (most capture on Windows and macOS).
    Bgra8,
    /// Two bytes a pixel, luma and chroma interleaved (most USB cameras).
    Yuyv,
    /// A plane of luma, then a quarter-size plane of interleaved chroma (most hardware decoders).
    Nv12,
}

impl PixelFormat {
    /// How many bytes a frame of `width` × `height` takes.
    pub const fn frame_bytes(self, width: u32, height: u32) -> usize {
        let pixels = width as usize * height as usize;
        match self {
            PixelFormat::Rgba8 | PixelFormat::Bgra8 => pixels * 4,
            PixelFormat::Yuyv => pixels * 2,
            PixelFormat::Nv12 => pixels + pixels / 2,
        }
    }
}

/// One way a source can capture: a size, a rate and a pixel layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct CaptureFormat {
    pub width: u32,
    pub height: u32,
    pub rate: FrameRate,
    pub pixels: PixelFormat,
}

impl CaptureFormat {
    pub const fn frame_bytes(&self) -> usize {
        self.pixels.frame_bytes(self.width, self.height)
    }
}

/// A capture source, as the device names it: stable while it's plugged
/// in, and again when it comes back if the platform can tell.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct CaptureSourceId(pub String);

impl From<&str> for CaptureSourceId {
    fn from(id: &str) -> CaptureSourceId {
        CaptureSourceId(id.into())
    }
}

/// A source there is now, and every format it can capture in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CaptureSource {
    pub id: CaptureSourceId,
    /// What a person calls it: "FaceTime HD Camera".
    pub name: String,
    pub formats: Vec<CaptureFormat>,
}

/// A frame, as it arrives. The pixels are the device's until the callback
/// returns: a recorder copies or encodes them then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapturedFrame<'a> {
    /// Its number since the source was opened, from 0. A gap is a frame the
    /// device dropped (and counted in [`Status::dropped`]).
    pub index: u64,
    /// When it was captured, on the device's own clock.
    pub captured_nanos: u64,
    /// [`CaptureFormat::frame_bytes`] long.
    pub pixels: &'a [u8],
}

/// What a recorder does once per frame, on the device's capture thread.
/// Never waits: a callback that's slow makes the device drop frames.
pub trait FrameCallback: Send + 'static {
    fn frame(&mut self, frame: &CapturedFrame<'_>);
}

impl<F: FnMut(&CapturedFrame<'_>) + Send + 'static> FrameCallback for F {
    fn frame(&mut self, frame: &CapturedFrame<'_>) {
        self(frame);
    }
}

/// What a device is doing: device state, read by anyone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Status {
    /// What it has open, if anything.
    pub open: Option<(CaptureSourceId, CaptureFormat)>,
    /// Frames handed to the callback since it opened.
    pub frames: u64,
    /// Frames the device dropped since it opened.
    pub dropped: u64,
    /// Times an open source went away (and was closed by it).
    pub lost: u64,
}

/// Why a device couldn't open.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum VideoDeviceError {
    #[error("there's no capture source {}", id.0)]
    NoSuchSource { id: CaptureSourceId },
    #[error("{} can't capture {}×{} at {}/{} fps in {:?}", id.0, format.width, format.height, format.rate.frames, format.rate.per, format.pixels)]
    Unsupported { id: CaptureSourceId, format: CaptureFormat },
    #[error("a source is already open")]
    AlreadyOpen,
    #[error("nothing is open")]
    NotOpen,
    #[error("the capture driver said: {why}")]
    Driver { why: String },
}

/// Capture sources, one open at a time.
pub trait VideoDevice: Send {
    /// What it's called, for status and logs.
    fn name(&self) -> String;

    /// Every source there is now, each with its formats.
    fn sources(&self) -> Vec<CaptureSource>;

    /// Open `source` in `format` and call `callback` once per frame from
    /// then on. Refused if something's open, there's no such source, or it
    /// doesn't list `format`; refused, nothing is open.
    fn open(&mut self, source: &CaptureSourceId, format: CaptureFormat, callback: Box<dyn FrameCallback>) -> Result<(), VideoDeviceError>;

    /// Stop capturing; no frame is delivered after it returns. Closing
    /// nothing does nothing.
    fn close(&mut self);

    fn status(&self) -> Status;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rate_is_exact_and_frames_start_where_they_should() {
        assert_eq!(FrameRate::NTSC.nanos(30_000), 1_001_000_000_000, "30,000 frames at 29.97 are 1,001 s");
        assert_eq!(FrameRate::PAL.frame_at(0.04), 1, "a time on a frame's start is that frame");
        assert_eq!(FrameRate::PAL.frame_at(0.0399), 0);
        assert_eq!(FrameRate::NTSC.frame_at(FrameRate::NTSC.seconds(1_799)), 1_799);
        assert_eq!(FrameRate::FILM.frame_at(-0.01), -1);
        assert!(FrameRate::NTSC.is_on_a_frame(FrameRate::NTSC.seconds(7)));
        assert!(!FrameRate::PAL.is_on_a_frame(0.05));
        assert_eq!((FrameRate::NTSC.timecode_base(), FrameRate::PAL.timecode_base()), (30, 25));
        assert!(!FrameRate::new(0, 1).is_valid() && !FrameRate::new(30, 0).is_valid() && FrameRate::NTSC.is_valid());
    }

    #[test]
    fn a_frame_takes_the_bytes_its_layout_says() {
        assert_eq!(PixelFormat::Rgba8.frame_bytes(4, 2), 32);
        assert_eq!(PixelFormat::Yuyv.frame_bytes(4, 2), 16);
        assert_eq!(PixelFormat::Nv12.frame_bytes(4, 2), 12);
    }
}
