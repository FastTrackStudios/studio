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
    fn path(&self, note: u8, velocity: u8) -> Option<PathBuf> {
        self.patch.resolve_zone(note, velocity, 0).map(|zone| zone.path)
    }

    /// The sample `note` plays at `velocity`, decoded if it isn't yet.
    #[must_use]
    pub fn warm(&self, note: u8, velocity: u8) -> PreloadStats {
        let decoded = match self.path(note, velocity) {
            Some(path) => self.cache.hold_16_bit(&path),
            None => {
                return PreloadStats {
                    failed: 1,
                    ..PreloadStats::default()
                };
            }
        };
        match decoded {
            Ok(None) => PreloadStats::default(),
            Ok(Some(bytes)) => PreloadStats {
                loaded: 1,
                bytes,
                ..PreloadStats::default()
            },
            Err(_) => PreloadStats {
                failed: 1,
                ..PreloadStats::default()
            },
        }
    }

    /// The sample `note` plays at `velocity`, to be decoded a little at a time
    /// while blocks are due. `None`: it is in already, or there is none.
    #[must_use]
    pub fn in_steps(&self, note: u8, velocity: u8) -> Option<InSteps> {
        self.cache.hold_16_bit_in_steps(&self.path(note, velocity)?)
    }

    /// Bytes of decoded sound held.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.cache.bytes()
    }

    /// Let go of every sample but those of `notes` (each a note and a
    /// velocity). A voice still sounding one keeps it until it ends.
    pub fn keep_only(&self, notes: impl IntoIterator<Item = (u8, u8)>) {
        let kept: std::collections::HashSet<PathBuf> = notes.into_iter().filter_map(|(note, velocity)| self.path(note, velocity)).collect();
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
