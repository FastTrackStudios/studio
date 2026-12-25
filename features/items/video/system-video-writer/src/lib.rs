//! The system's video writer: what a recording is written with, no codec
//! bundled.
//!
//! - **macOS**: AVFoundation's `AVAssetWriter`, H.264 in a QuickTime
//!   movie, frames handed over as 32-bit BGRA pixel buffers from its own
//!   pool, each at its slot's time (`n / rate`). The system's encoder: no
//!   licence question.
//! - **Everywhere else, for now**: refused with `EncodeError::NotAvailable`,
//!   saying what would do it (FFmpeg's libavcodec or GStreamer on Linux,
//!   Media Foundation's sink writer on Windows): the owner's licence
//!   decisions, as for the decoder.

use std::{path::PathBuf, sync::Mutex};

use media::MediaId;
use video::FrameRate;
use video_decoder::writer::{EncodeError, VideoEncoder, VideoFileWriter};

#[cfg(target_os = "macos")]
mod avfoundation;

/// The system's writer.
pub struct SystemWriter {
    folder: Mutex<PathBuf>,
}

impl Default for SystemWriter {
    fn default() -> SystemWriter {
        SystemWriter::new()
    }
}

impl SystemWriter {
    pub fn new() -> SystemWriter {
        SystemWriter {
            folder: Mutex::new(PathBuf::from(".")),
        }
    }

    /// Whether this platform writes video here.
    pub const fn available() -> bool {
        cfg!(target_os = "macos")
    }

    fn path(&self, file: &MediaId) -> PathBuf {
        let path = std::path::Path::new(&file.0);
        if path.is_absolute() {
            return path.to_path_buf();
        }
        self.folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).join(path)
    }
}

impl VideoEncoder for SystemWriter {
    fn create(&self, file: &MediaId, width: u32, height: u32, rate: FrameRate) -> Result<Box<dyn VideoFileWriter>, EncodeError> {
        let path = self.path(file);
        // Never over a file: it's likely the take before this one.
        if path.exists() {
            return Err(EncodeError::Failed {
                file: file.clone(),
                why: "there's already a file of that name; give this one another".into(),
            });
        }
        #[cfg(target_os = "macos")]
        return avfoundation::create(file, &path, width, height, rate).map(|writer| Box::new(writer) as Box<dyn VideoFileWriter>);
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (path, width, height, rate);
            let why = if cfg!(target_os = "linux") {
                "Linux has no system video encoder; FFmpeg or GStreamer would be one (a licence decision for the owner)"
            } else if cfg!(target_os = "windows") {
                "Media Foundation's sink writer would be Windows' (not built yet)"
            } else {
                "no system video encoder on this platform"
            };
            Err(EncodeError::NotAvailable { why: why.into() })
        }
    }

    fn set_folder(&self, folder: &str) {
        *self.folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = PathBuf::from(folder);
    }
}

#[cfg(test)]
mod tests;
