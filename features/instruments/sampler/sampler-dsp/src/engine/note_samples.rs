//! An engine's samples, reached from beside it: what decodes them where the
//! engine itself has gone to the real-time side and no decoder thread runs
//! (a browser's worklet).

use std::path::PathBuf;
use std::sync::Arc;

use super::SampleEngine;
use super::cache::{InSteps, PreloadStats, SampleCache};
use crate::PlayerPatch;

/// The samples a zoned patch's notes play, decoded only as asked for and held
/// as 16-bit PCM: half of what floats take. What one handle decodes, the
/// engine it came from plays. Decoding blocks and allocates, so never while a
/// block is due.
#[derive(Clone)]
pub struct NoteSamples {
    patch: Arc<PlayerPatch>,
    cache: SampleCache,
}

impl NoteSamples {
    /// Every sample a stroke may take: the next of a key's round robin is
    /// another one.
    fn paths(&self, note: u8, velocity: u8) -> Vec<PathBuf> {
        self.patch.resolve_zone_candidates(note, velocity)
    }

    /// The samples `note` plays at `velocity`, decoded if they aren't yet.
    #[must_use]
    pub fn warm(&self, note: u8, velocity: u8) -> PreloadStats {
        let mut stats = PreloadStats::default();
        let paths = self.paths(note, velocity);
        if paths.is_empty() {
            stats.failed = 1;
        }
        for path in paths {
            match self.cache.hold_16_bit(&path) {
                Ok(None) => {}
                Ok(Some(bytes)) => {
                    stats.loaded += 1;
                    stats.bytes += bytes;
                }
                Err(_) => stats.failed += 1,
            }
        }
        stats
    }

    /// The samples `note` plays at `velocity` that aren't in, each to be decoded a
    /// little at a time while blocks are due.
    #[must_use]
    pub fn in_steps(&self, note: u8, velocity: u8) -> Vec<InSteps> {
        let paths = self.paths(note, velocity);
        paths.iter().filter_map(|path| self.cache.hold_16_bit_in_steps(path)).collect()
    }

    /// Bytes of decoded sound held.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.cache.bytes()
    }

    /// Let go of every sample but those of `notes` (each a note and a
    /// velocity). A voice still sounding one keeps it until it ends.
    pub fn keep_only(&self, notes: impl IntoIterator<Item = (u8, u8)>) {
        let kept: std::collections::HashSet<PathBuf> = notes.into_iter().flat_map(|(note, velocity)| self.paths(note, velocity)).collect();
        for path in self.patch.sample_paths().filter(|path| !kept.contains(*path)) {
            let _ = self.cache.take_loaded(path);
        }
    }
}

impl SampleEngine {
    /// Its samples, to decode from beside it. `None` for a library that isn't
    /// zoned: which sample a note plays there is the engine's own state.
    #[must_use]
    pub fn note_samples(&self) -> Option<NoteSamples> {
        self.patch.is_zoned().then(|| NoteSamples {
            patch: self.patch.clone(),
            cache: self.cache.clone(),
        })
    }
}
