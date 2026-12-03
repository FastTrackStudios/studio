//! A frames file: what DMX out put on the wire, frame by frame, for
//! looking at headless.
//!
//! The format is `light_frames::Golden`'s (`lighting-data`'s
//! `data/goldens/*.frames.zz`): raw frames deflated with zlib, each frame
//! `universes × 512` bytes, at a fixed rate (`--hz`, 40 by default). The
//! file says neither its rate nor its universes, so both are given. Read
//! here rather than through `light-frames`, which is a test fake an app
//! may not depend on; the arithmetic is the same.

use crate::DmxUniverses;
use std::io::Read as _;
use std::path::Path;

/// Channels in a universe.
pub const CHANNELS: usize = 512;

/// Recorded frames, every universe, at a fixed rate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FramesFile {
    /// Frames a second.
    pub hz: u32,
    /// The universes each frame carries, in order.
    pub universes: Vec<u16>,
    /// Every frame, `universes.len() × 512` bytes, end to end.
    raw: Vec<u8>,
}

/// Why a frames file couldn't be read.
#[derive(Debug, thiserror::Error)]
pub enum FramesError {
    /// The file isn't there or doesn't inflate.
    #[error("reading frames from {path}: {why}")]
    Read { path: String, why: String },
    /// Its length isn't whole frames.
    #[error("{bytes} bytes isn't a whole number of {frame}-byte frames")]
    Torn { bytes: usize, frame: usize },
    /// A rate of zero frames a second.
    #[error("a frames file plays at one frame a second or more")]
    NoRate,
}

impl FramesFile {
    /// Raw frames deflated (zlib), as `lighting-data`'s goldens are.
    ///
    /// # Errors
    /// The file doesn't read, doesn't inflate, or isn't whole frames.
    pub fn read(path: &Path, hz: u32, universes: &[u16]) -> Result<Self, FramesError> {
        let read = |why: String| FramesError::Read { path: path.display().to_string(), why };
        let packed = std::fs::read(path).map_err(|e| read(e.to_string()))?;
        let mut raw = Vec::new();
        flate2::read::ZlibDecoder::new(packed.as_slice())
            .read_to_end(&mut raw)
            .map_err(|e| read(e.to_string()))?;
        Self::from_raw(raw, hz, universes)
    }

    /// Frames from raw bytes, `universes.len() × 512` each.
    ///
    /// # Errors
    /// The bytes aren't whole frames, or the rate is zero.
    pub fn from_raw(raw: Vec<u8>, hz: u32, universes: &[u16]) -> Result<Self, FramesError> {
        if hz == 0 {
            return Err(FramesError::NoRate);
        }
        let universes = if universes.is_empty() { vec![1] } else { universes.to_vec() };
        let frame = CHANNELS * universes.len();
        if raw.len() % frame != 0 {
            return Err(FramesError::Torn { bytes: raw.len(), frame });
        }
        Ok(Self { hz, universes, raw })
    }

    /// How many frames.
    #[must_use]
    pub fn len(&self) -> usize {
        self.raw.len() / self.frame_len()
    }

    /// No frames at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }

    /// The file's length in seconds.
    #[must_use]
    pub fn seconds(&self) -> f64 {
        self.len() as f64 / f64::from(self.hz)
    }

    fn frame_len(&self) -> usize {
        CHANNELS * self.universes.len()
    }

    /// The frame shown at `seconds`: frame k covers `[k / hz, (k + 1) / hz)`.
    /// A hair of slack absorbs the rounding in `k as f64 / hz`, so second
    /// `k / hz` is frame k and never k − 1. Before zero is frame 0; past
    /// the end is an index past the last frame.
    #[must_use]
    pub fn index_at(&self, seconds: f64) -> usize {
        let at = seconds.max(0.0).mul_add(f64::from(self.hz), 1e-6).floor();
        // Saturating: `as` clamps a float too large for usize.
        at as usize
    }

    /// Frame `k`: every universe's 512 bytes, end to end.
    #[must_use]
    pub fn frame(&self, k: usize) -> Option<&[u8]> {
        let len = self.frame_len();
        self.raw.get(k.checked_mul(len)?..k.checked_add(1)?.checked_mul(len)?)
    }

    /// Frame `k`'s 512 bytes of `universe`, if the file carries it.
    #[must_use]
    pub fn universe(&self, k: usize, universe: u16) -> Option<&[u8]> {
        let slot = self.universes.iter().position(|u| *u == universe)?;
        self.frame(k)?.get(slot * CHANNELS..(slot + 1) * CHANNELS)
    }

    /// Writes frame `k` into the universes the decoder reads. Nothing for
    /// a frame past the end.
    pub fn write_frame(&self, k: usize, dmx: &DmxUniverses) {
        for universe in &self.universes {
            if let Some(bytes) = self.universe(k, *universe) {
                dmx.write_universe(*universe, bytes);
            }
        }
    }
}
