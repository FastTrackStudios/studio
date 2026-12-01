//! A cooked show as the real-time side holds it: the timeline cut into
//! chunks of [`CHUNK`] frames, each a [`Schedule`] of its own, so an edit
//! recooks the chunks at the playhead first and the rest after, and a new
//! version shares every chunk it didn't recook with the one before it.
//!
//! A chunk not cooked yet (`None`) plays nothing new: the lights hold what
//! they last showed until the playhead reaches a cooked one.

use std::sync::Arc;

use crate::schedule::Schedule;

/// Frames in a chunk: 2 s at 40 frames a second.
pub const CHUNK: u64 = 80;

/// The show's frames, chunk by chunk.
#[derive(Debug, Clone, Default)]
pub struct Cooked {
    /// The engine's sample rate the frames are counted at.
    pub rate: u32,
    /// DMX frames a second.
    pub hz: u32,
    /// The universes every chunk drives, in its slots.
    pub universes: Vec<u16>,
    /// Chunk `c` holds frames `c * CHUNK .. (c + 1) * CHUNK`.
    pub chunks: Vec<Option<Arc<Schedule>>>,
    /// Which edit this is the cook of, counted by the cooker.
    pub generation: u64,
    /// Which hand take it is (0 for anything else): a new take starts its
    /// own clock; a version of an older take than one released is ignored.
    pub take: u64,
}

impl Cooked {
    /// Nothing cooked, `frames` long.
    #[must_use]
    pub fn empty(rate: u32, hz: u32, universes: Vec<u16>, frames: u64, generation: u64) -> Cooked {
        let count = usize::try_from(frames.div_ceil(CHUNK)).unwrap_or(0);
        Cooked {
            rate,
            hz: hz.max(1),
            universes,
            chunks: vec![None; count],
            generation,
            take: 0,
        }
    }

    /// The next version of `before`: its chunks kept where the frames are
    /// counted the same way (same rate, frames a second and universes),
    /// for the cooker to replace one by one.
    #[must_use]
    pub fn after(before: &Cooked, rate: u32, hz: u32, universes: Vec<u16>, frames: u64, generation: u64) -> Cooked {
        let mut next = Cooked::empty(rate, hz, universes, frames, generation);
        if before.rate == next.rate && before.hz == next.hz && before.universes == next.universes {
            for (slot, old) in next.chunks.iter_mut().zip(&before.chunks) {
                slot.clone_from(old);
            }
        }
        next
    }

    /// Frames it covers, cooked or not.
    #[must_use]
    pub fn frames(&self) -> u64 {
        u64::try_from(self.chunks.len()).unwrap_or(0) * CHUNK
    }

    /// The chunk that holds frame `k`, if it's cooked.
    #[must_use]
    pub fn chunk(&self, k: u64) -> Option<&Schedule> {
        let c = usize::try_from(k / CHUNK).ok()?;
        self.chunks.get(c)?.as_deref()
    }

    /// Whether frames `a` and `b` are in the same chunk.
    #[must_use]
    pub const fn same_chunk(a: u64, b: u64) -> bool {
        a / CHUNK == b / CHUNK
    }

    /// The frame that holds timeline sample `at`: before the start, the
    /// first; past the end, the last.
    #[must_use]
    pub fn frame_at(&self, at: i64) -> u64 {
        let at = u128::try_from(at.max(0)).unwrap_or(0);
        let k = at * u128::from(self.hz.max(1)) / u128::from(self.rate.max(1));
        u64::try_from(k).unwrap_or(u64::MAX).min(self.frames().saturating_sub(1))
    }

    /// The timeline sample frame `k` starts on.
    #[must_use]
    pub fn start_of(&self, k: u64) -> i64 {
        i64::try_from(show_player::frame_start(k, self.rate, self.hz)).unwrap_or(i64::MAX)
    }

    /// Whether every chunk is cooked.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.chunks.iter().all(Option::is_some)
    }

    /// The whole show as one: a schedule cooked at once, cut into chunks.
    /// For tests and for what's cooked in one go.
    #[must_use]
    pub fn whole(schedule: &Schedule) -> Cooked {
        let mut cooked = Cooked::empty(schedule.rate, schedule.hz, schedule.universes.clone(), schedule.first + schedule.len(), 0);
        for (c, slot) in cooked.chunks.iter_mut().enumerate() {
            let from = c as u64 * CHUNK;
            let until = (from + CHUNK).min(schedule.first + schedule.len());
            *slot = Some(Arc::new(schedule.slice(from, until)));
        }
        cooked
    }
}
