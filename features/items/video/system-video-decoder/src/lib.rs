//! The system's video decoder: what the platform itself decodes, no codec
//! bundled.
//!
//! - **macOS**: AVFoundation (`AVAssetReader`), through the system
//!   frameworks: whatever QuickTime plays (H.264, HEVC, ProRes, Motion JPEG,
//!   in .mov and .mp4). No licence question: the codecs are the system's.
//! - **Everywhere else, for now**: every call is refused with
//!   `DecodeError::NotAvailable`, saying why. What each would use, and the
//!   question each raises, is the owner's decision:
//!   - Linux: FFmpeg (libavcodec; LGPL-2.1 when built without the GPL
//!     parts, GPL with x264/x265; patent licences for H.264/HEVC are the
//!     distributor's question), or GStreamer (LGPL; its codecs come as
//!     plugins of their own licences, "ugly"/"bad" sets included).
//!   - Windows: Media Foundation (the system's, as AVFoundation is here; no
//!     bundled codec, HEVC only where the user installed its extension).
//!
//! A frame is converted to RGBA and scaled to the pool's frame size
//! (nearest pixel) as it's written.

use std::{path::PathBuf, sync::Mutex};

use media::MediaId;
use video_decoder::{DecodeError, FrameReader, VideoDecoder};
use video_item::VideoInfo;

#[cfg(target_os = "macos")]
mod avfoundation;

/// The system's decoder.
pub struct SystemDecoder {
    folder: Mutex<PathBuf>,
}

impl Default for SystemDecoder {
    fn default() -> SystemDecoder {
        SystemDecoder::new()
    }
}

impl SystemDecoder {
    pub fn new() -> SystemDecoder {
        SystemDecoder {
            folder: Mutex::new(PathBuf::from(".")),
        }
    }

    /// Whether this platform has a decoder here.
    pub const fn available() -> bool {
        cfg!(target_os = "macos")
    }

    fn path(&self, id: &MediaId) -> PathBuf {
        let path = std::path::Path::new(&id.0);
        if path.is_absolute() {
            return path.to_path_buf();
        }
        self.folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).join(path)
    }

    fn found(&self, id: &MediaId) -> Result<PathBuf, DecodeError> {
        let path = self.path(id);
        if path.is_file() {
            Ok(path)
        } else {
            Err(DecodeError::NotFound { id: id.clone() })
        }
    }
}

/// Why there's no decoder on this platform.
#[cfg(not(target_os = "macos"))]
fn not_here() -> DecodeError {
    let why = if cfg!(target_os = "linux") {
        "Linux has no system video decoder; FFmpeg or GStreamer would be one (a licence decision for the owner)"
    } else if cfg!(target_os = "windows") {
        "Media Foundation would be Windows' (not built yet)"
    } else {
        "no system video decoder on this platform"
    };
    DecodeError::NotAvailable { why: why.into() }
}

impl VideoDecoder for SystemDecoder {
    fn probe(&self, id: &MediaId) -> Result<VideoInfo, DecodeError> {
        let path = self.found(id)?;
        #[cfg(target_os = "macos")]
        return avfoundation::probe(id, &path);
        #[cfg(not(target_os = "macos"))]
        {
            let _ = path;
            Err(not_here())
        }
    }

    fn open(&self, id: &MediaId) -> Result<Box<dyn FrameReader>, DecodeError> {
        let path = self.found(id)?;
        #[cfg(target_os = "macos")]
        return avfoundation::open(id, &path).map(|reader| Box::new(reader) as Box<dyn FrameReader>);
        #[cfg(not(target_os = "macos"))]
        {
            let _ = path;
            Err(not_here())
        }
    }

    fn set_folder(&self, folder: &str) {
        *self.folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = PathBuf::from(folder);
    }
}

#[cfg(test)]
mod tests;
