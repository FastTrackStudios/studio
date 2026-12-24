//! The frame pool: every frame a picture can be in, allocated before the
//! real-time thread starts, and handed round by [`FrameHandle`].
//!
//! A slot is written by one writer at a time (a decoder's reader, a
//! capture): [`FramePool::take`] claims a free slot, the writer fills it
//! ([`Writing`]), and [`Writing::finish`] publishes it under a new handle.
//! The handle carries the slot's generation, so a handle to a frame that
//! has since been released and written again reads as gone, never as the
//! new picture. The writer's owner keeps a frame held while a handle to it
//! may still be in flight (the graph's latency, a display's frame) and
//! then [`FramePool::release`]s it.
//!
//! Readers ([`FramePool::read`]) never wait: a reader checks the generation
//! before and after it reads (a release fence after the generation moves,
//! an acquire fence before it's checked again), so a read that overlapped a
//! rewrite says so. Pixels are RGBA, one `AtomicU32` each (`0xRRGGBBAA`),
//! so none of this needs `unsafe`. Nothing here allocates after [`FramePool::new`].

use alloc::boxed::Box;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering, fence};

use crate::FrameHandle;

/// Slots a pool can hold: the low bits of a handle name the slot.
pub const MAX_SLOTS: u32 = 1 << SLOT_BITS;
const SLOT_BITS: u32 = 10;

/// An RGBA pixel, `0xRRGGBBAA`.
pub const fn rgba(red: u8, green: u8, blue: u8, alpha: u8) -> u32 {
    (red as u32) << 24 | (green as u32) << 16 | (blue as u32) << 8 | alpha as u32
}

struct Slot {
    /// Odd while being written; moves on every write.
    generation: AtomicU32,
    held: AtomicBool,
    /// What the writer said the frame is (a source frame's index).
    index: AtomicU64,
    pixels: Box<[AtomicU32]>,
}

/// Frames of one size, allocated up front.
pub struct FramePool {
    width: u32,
    height: u32,
    slots: Box<[Slot]>,
}

impl core::fmt::Debug for FramePool {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FramePool")
            .field("size", &(self.width, self.height))
            .field("slots", &self.slots.len())
            .field("held", &self.held())
            .finish()
    }
}

impl FramePool {
    /// `slots` frames (at most [`MAX_SLOTS`]) of `width × height`, black.
    pub fn new(slots: u32, width: u32, height: u32) -> FramePool {
        let pixels = width as usize * height as usize;
        let slots = (0..slots.clamp(1, MAX_SLOTS))
            .map(|_| Slot {
                generation: AtomicU32::new(0),
                held: AtomicBool::new(false),
                index: AtomicU64::new(0),
                pixels: (0..pixels).map(|_| AtomicU32::new(rgba(0, 0, 0, 255))).collect(),
            })
            .collect();
        FramePool { width, height, slots }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn slots(&self) -> usize {
        self.slots.len()
    }

    /// How many slots are held now.
    pub fn held(&self) -> usize {
        self.slots.iter().filter(|slot| slot.held.load(Ordering::Relaxed)).count()
    }

    /// A free slot to write, if there is one. Never waits.
    pub fn take(&self) -> Option<Writing<'_>> {
        let (n, slot) = self.slots.iter().enumerate().find(|(_, slot)| {
            slot.held
                .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
        })?;
        slot.generation.fetch_add(1, Ordering::Relaxed);
        fence(Ordering::Release);
        Some(Writing { pool: self, slot: n })
    }

    fn slot_of(&self, handle: FrameHandle) -> Option<(&Slot, u32)> {
        let slot = self.slots.get((handle.0 & (MAX_SLOTS - 1)) as usize)?;
        Some((slot, handle.0 >> SLOT_BITS))
    }

    /// Let a frame's slot be written again: a frame no handle in flight
    /// names. A handle that is already stale does nothing.
    pub fn release(&self, handle: FrameHandle) {
        if let Some((slot, generation)) = self.slot_of(handle)
            && slot.generation.load(Ordering::Relaxed) & GENERATION_MASK == generation
        {
            slot.held.store(false, Ordering::Release);
        }
    }

    /// The frame `handle` names, read by `f` (pixels `0xRRGGBBAA`, rows top
    /// first, and the writer's index), if it's still that frame afterwards.
    /// Never waits.
    pub fn read<R>(&self, handle: FrameHandle, f: impl FnOnce(&FrameRead<'_>) -> R) -> Option<R> {
        let (slot, generation) = self.slot_of(handle)?;
        let before = slot.generation.load(Ordering::Acquire);
        if before & 1 == 1 || before & GENERATION_MASK != generation {
            return None;
        }
        let read = f(&FrameRead {
            width: self.width,
            height: self.height,
            index: slot.index.load(Ordering::Relaxed),
            pixels: &slot.pixels,
        });
        fence(Ordering::Acquire);
        (slot.generation.load(Ordering::Relaxed) == before).then_some(read)
    }

    /// The index the frame `handle` names was written as, if it's still that frame.
    pub fn index(&self, handle: FrameHandle) -> Option<u64> {
        self.read(handle, |frame| frame.index)
    }
}

/// The generation bits a handle keeps.
const GENERATION_MASK: u32 = u32::MAX >> SLOT_BITS;

/// A slot being written. Dropped without [`finish`](Writing::finish), it's free again.
pub struct Writing<'a> {
    pool: &'a FramePool,
    slot: usize,
}

impl Writing<'_> {
    pub fn size(&self) -> (u32, u32) {
        self.pool.size()
    }

    /// The pixels, rows top first, to store into (`0xRRGGBBAA`).
    pub fn pixels(&self) -> &[AtomicU32] {
        &self.pool.slots[self.slot].pixels
    }

    /// Every pixel `colour`.
    pub fn fill(&self, colour: u32) {
        self.pixels().iter().for_each(|pixel| pixel.store(colour, Ordering::Relaxed));
    }

    /// Publish it as frame `index`: its handle, held until released.
    pub fn finish(self, index: u64) -> FrameHandle {
        let slot = &self.pool.slots[self.slot];
        slot.index.store(index, Ordering::Relaxed);
        let generation = slot.generation.fetch_add(1, Ordering::Release) + 1;
        let handle = FrameHandle(((generation & GENERATION_MASK) << SLOT_BITS) | self.slot as u32);
        core::mem::forget(self);
        handle
    }
}

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        let slot = &self.pool.slots[self.slot];
        slot.generation.fetch_add(1, Ordering::Release);
        slot.held.store(false, Ordering::Release);
    }
}

/// A frame being read.
pub struct FrameRead<'a> {
    pub width: u32,
    pub height: u32,
    /// What its writer said it is.
    pub index: u64,
    pixels: &'a [AtomicU32],
}

impl FrameRead<'_> {
    /// The pixel at `(x, y)`, `0xRRGGBBAA` (black past the edge).
    pub fn pixel(&self, x: u32, y: u32) -> u32 {
        if x >= self.width || y >= self.height {
            return rgba(0, 0, 0, 255);
        }
        self.pixels[(y as usize) * self.width as usize + x as usize].load(Ordering::Relaxed)
    }

    /// Every pixel into `into` (as many as fit), rows top first.
    pub fn copy_to(&self, into: &mut [u32]) {
        for (into, pixel) in into.iter_mut().zip(self.pixels.iter()) {
            *into = pixel.load(Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_written_read_and_released() {
        let pool = FramePool::new(2, 4, 2);
        let writing = pool.take().expect("a free slot");
        writing.fill(rgba(10, 20, 30, 255));
        let handle = writing.finish(7);
        assert_eq!(
            pool.read(handle, |frame| (frame.index, frame.pixel(3, 1))),
            Some((7, rgba(10, 20, 30, 255)))
        );
        assert_eq!(pool.held(), 1);
        pool.release(handle);
        assert_eq!(pool.held(), 0);
    }

    #[test]
    fn a_handle_to_a_frame_written_again_reads_as_gone() {
        let pool = FramePool::new(1, 1, 1);
        let first = pool.take().unwrap().finish(1);
        assert!(pool.take().is_none(), "the one slot is held");
        pool.release(first);
        let second = pool.take().unwrap().finish(2);
        assert_ne!(first, second);
        assert_eq!(pool.index(first), None, "not the new picture");
        assert_eq!(pool.index(second), Some(2));
        pool.release(first);
        assert_eq!(pool.held(), 1, "a stale release does nothing");
    }

    #[test]
    fn a_write_given_up_frees_its_slot_and_a_read_during_a_write_says_so() {
        let pool = FramePool::new(1, 2, 2);
        let handle = pool.take().unwrap().finish(1);
        pool.release(handle);
        let writing = pool.take().unwrap();
        assert_eq!(pool.index(handle), None);
        drop(writing);
        assert_eq!(pool.held(), 0);
        assert_eq!(pool.slots(), 1);
        assert_eq!(FramePool::new(5_000, 1, 1).slots(), MAX_SLOTS as usize);
    }
}
