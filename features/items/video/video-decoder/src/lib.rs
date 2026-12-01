//! The video decoder contract: what a video file is ([`VideoDecoder::probe`])
//! and its pictures, one frame at a time, into frames of the pool
//! ([`FrameReader::frame`] into a [`video::Writing`]).
//!
//! **Where it runs.** Decoding is slow and may block on a disk or a system
//! framework. It's called on a reader thread of its own (the video item
//! player's, a capture's), and on the control side to probe; **never on the
//! audio thread or the graph's**, which only pass the pool's handles.
//!
//! **What a reader does.** It's opened per file, for one thread. Frames read
//! in order are cheap; [`FrameReader::seek`] says where reading goes on
//! from, and asking for a frame that isn't next seeks first. A frame is
//! scaled into the pool's frame size as it's written (nearest pixel; the
//! picture's own edits, its crop and fit, are the display's).
//!
//! **Where there's no decoder** (a platform without one yet), every call
//! is refused with [`DecodeError::NotAvailable`], typed, never a panic.
//!
//! Every implementation keeps the promises in `video-decoder-conformance`;
//! `video-decoder-fake` is for tests of what holds one: its frames are
//! solid colours numbered by their index.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{boxed::Box, string::String, sync::Arc};

use media::MediaId;
use serde::{Deserialize, Serialize};
use video::Writing;
use video_item::VideoInfo;

/// Why a decoder couldn't.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum DecodeError {
    #[error("there's no file at {}", id.0)]
    NotFound { id: MediaId },
    #[error("{} couldn't be decoded: {why}", id.0)]
    Unreadable { id: MediaId, why: String },
    #[error("frame {frame} is past the end ({frames} frames)")]
    PastTheEnd { frame: u64, frames: u64 },
    /// No decoder on this platform (yet): what it would take.
    #[error("no video decoder here: {why}")]
    NotAvailable { why: String },
}

/// Opens video files. Shared (`Arc`) between the control side and readers.
pub trait VideoDecoder: Send + Sync {
    /// What `id` is: its frame rate, size, pixel aspect, length in frames
    /// and whether it has sound. From its header; on the control side.
    fn probe(&self, id: &MediaId) -> Result<VideoInfo, DecodeError>;

    /// A reader of `id`'s frames, for one thread.
    fn open(&self, id: &MediaId) -> Result<Box<dyn FrameReader>, DecodeError>;

    /// Where relative ids are found from now on: the project's folder.
    fn set_folder(&self, folder: &str);
}

/// A decoder, shared.
pub type VideoDecoderRef = Arc<dyn VideoDecoder>;

/// One file's frames, read by one thread.
pub trait FrameReader: Send {
    /// What the file is (as [`VideoDecoder::probe`] says).
    fn info(&self) -> VideoInfo;

    /// Read on from frame `frame`: the next [`frame`](FrameReader::frame)
    /// asked for after this is cheap if it's this one.
    fn seek(&mut self, frame: u64) -> Result<(), DecodeError>;

    /// Frame `frame` into `into`, scaled to its size; seeks first if it
    /// isn't the next. Past the end: [`DecodeError::PastTheEnd`].
    fn frame(&mut self, frame: u64, into: &Writing<'_>) -> Result<(), DecodeError>;
}

/// The test card every video test shares: frame `n` is one solid colour
/// that says `n` within a lossy codec's error (red steps by 10 a frame
/// through 25, green the other way; blue counts blocks of 25 in steps of
/// 20), for the first 325 frames.
/// The fake decoder's frames, and the committed clip's (made to match).
pub mod card {
    use video::rgba;

    /// Frame `n`'s colour, `0xRRGGBBAA`.
    pub fn numbered(n: u64) -> u32 {
        let step = (n % 25) as u8 * 10;
        rgba(step, 250 - step, (n / 25 % 13) as u8 * 20, 255)
    }

    /// The frame a colour says it is: red to the nearest step, blue as its
    /// block.
    pub fn number_of(colour: u32) -> u64 {
        let (red, blue) = ((colour >> 24) & 0xff, (colour >> 8) & 0xff);
        u64::from(((blue + 10) / 20).min(12)) * 25 + u64::from(((red + 5) / 10).min(24))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn every_frame_reads_back_and_a_little_error_doesnt_change_it() {
            for n in 0..325 {
                assert_eq!(number_of(numbered(n)), n);
            }
            let off = numbered(38).wrapping_add(4 << 24).wrapping_add(9 << 8);
            assert_eq!(number_of(off), 38);
        }
    }
}

/// Writing a video file: what a recording leaves. Called on a writer
/// thread, never the audio or graph thread.
pub mod writer {
    use alloc::{boxed::Box, string::String, sync::Arc};

    use media::MediaId;
    use serde::{Deserialize, Serialize};
    use video::FrameRate;

    /// Why a file couldn't be written.
    #[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
    #[serde(tag = "error", rename_all = "snake_case")]
    pub enum EncodeError {
        /// No encoder on this platform (yet): what it would take.
        #[error("no video encoder here: {why}")]
        NotAvailable { why: String },
        #[error("{} couldn't be written: {why}", file.0)]
        Failed { file: MediaId, why: String },
    }

    /// Makes video files.
    pub trait VideoEncoder: Send + Sync {
        /// A new file `file` (relative to the folder, or absolute) of
        /// `width × height` frames at `rate`, to be written frame by frame.
        fn create(&self, file: &MediaId, width: u32, height: u32, rate: FrameRate) -> Result<Box<dyn VideoFileWriter>, EncodeError>;

        /// Where relative files go from now on: the project's folder.
        fn set_folder(&self, folder: &str);
    }

    /// An encoder, shared.
    pub type VideoEncoderRef = Arc<dyn VideoEncoder>;

    /// Why a capture action couldn't be done: the recording's rules, the
    /// device, or the file.
    #[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
    #[serde(tag = "refused", rename_all = "snake_case")]
    pub enum CaptureError {
        #[error(transparent)]
        Record { error: video_item::RecordError },
        #[error(transparent)]
        Device { error: video_device::VideoDeviceError },
        #[error(transparent)]
        Encode { error: EncodeError },
    }

    /// One file being written, by one thread.
    pub trait VideoFileWriter: Send {
        /// The next frame, RGBA rows top first (`width × height × 4`
        /// bytes), written `1 + repeat` times: a late frame fills the
        /// slots before it.
        fn write(&mut self, rgba: &[u8], repeat: u64) -> Result<(), EncodeError>;

        /// Finish the file: how many frames it holds.
        fn finish(self: Box<Self>) -> Result<u64, EncodeError>;
    }
}
