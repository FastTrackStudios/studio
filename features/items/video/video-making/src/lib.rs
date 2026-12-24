//! What the engine asks of whoever plays and records its video: the video
//! item kind (its document part and its player), the frames its pictures
//! are decoded into, probing a file, and capture from a device into the
//! session. The engine keeps each track's video outlet and the picture
//! showing; what decodes and writes video comes from the [`VideoMaking`]
//! an app's assembly gives it (`system-video` for Studio and Session). An
//! app given none (Ignition) links no decoder or writer: a video item
//! plays nothing, and `video_capture.*` is refused by name ([`VIDEO`]).
//!
//! Moved out of `studio-engine`'s `parts/video.rs` and its start as it was.

use std::sync::Arc;

use item::ItemKinds;
use media::MediaId;
use video::{FrameHandle, FramePool};
use video_decoder::writer::CaptureError;
use video_device::VideoDevice;
use video_item::{RecordAction, VideoInfo};
use video_item::recording::{RecordState, Recording};

/// The video part's name, as a refusal says it.
pub const VIDEO: &str = "video";

/// Frames a pool holds, and their size: what a picture is decoded to (a
/// quarter of HD; the display scales it).
pub const VIDEO_FRAMES: u32 = 96;

pub const VIDEO_SIZE: (u32, u32) = (480, 270);

/// Makes an engine its video: a reader, a pool and a recorder of its own.
pub trait VideoMaking: Send + Sync {
    /// An engine's video, started. `offline`: the engine renders on demand
    /// rather than to a sound card, so its players wait for the frame they
    /// show instead of showing the one before it.
    ///
    /// # Errors
    /// Its reader or writer thread didn't start.
    fn start(&self, offline: bool) -> std::io::Result<Arc<dyn Video>>;
}

/// The video makers an engine is given, shared.
pub type VideoMakingRef = Arc<dyn VideoMaking>;

/// One engine's video.
pub trait Video: Send + Sync {
    /// `kinds` with the video kind added: its document part and its player.
    fn kinds(&self, kinds: ItemKinds) -> ItemKinds;
    /// Where relative media is found now.
    fn set_folder(&self, folder: &str);
    /// The frames pictures are decoded into.
    fn pool(&self) -> &Arc<FramePool>;
    /// The black frame shown where no item does.
    fn black(&self) -> Option<FrameHandle>;
    /// The decoder the video kind reads files with.
    fn decoder(&self) -> video_decoder::VideoDecoderRef;
    /// What `source` is, from its header; `None` when it can't be read.
    fn probe(&self, source: &MediaId) -> Option<VideoInfo>;
    /// Record from `device` from now on: whatever was open closes, and a
    /// recording running is stopped without its items.
    fn set_device(&self, device: Box<dyn VideoDevice>);
    /// A capture action: arming opens the source, disarming closes it,
    /// starting opens the file, stopping finishes it and gives what ran.
    ///
    /// # Errors
    /// The device or the writer refused it.
    fn capture(&self, action: &RecordAction) -> Result<Option<Recording>, CaptureError>;
    /// Where recording is.
    fn capture_state(&self) -> RecordState;
}
