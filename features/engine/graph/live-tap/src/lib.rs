//! A live tap: one point of the mix copied out of the audio thread while
//! the song plays, for whoever measures it (`listen.read_live_taps`).
//!
//! Made together by [`live_tap`], off the audio thread, with room for the
//! seconds it keeps:
//! - [`LiveTapProcessor`], a node with one audio input and no output:
//!   each block's frames (stereo; a mono input on both sides) go into a
//!   preallocated ring that **overwrites**: it never waits for a reader and
//!   never has no room. A block that overwrites frames no reader has read
//!   yet is counted ([`TapCounts::dropped_blocks`]), so a reader that's late
//!   or gone shows, and costs the audio thread nothing.
//! - [`TapReader`], for the control side: the last frames heard
//!   ([`TapReader::last`]), and what the tap counts.
//!
//! The ring's samples are atomics: the node stores a block's frames, then
//! how many it has written (release); the reader loads that (acquire),
//! copies, loads it again and keeps only the frames the node can't have
//! written over while it copied. Nothing waits on either side.

mod outgoing;

pub use outgoing::{Mark, Outgoing, OutgoingReader, OutgoingTap, Taken, outgoing};

use std::sync::{
    Arc,
    atomic::{AtomicU32, AtomicU64, Ordering},
};

use audio::Audio;
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;

struct Ring {
    /// `capacity` frames, interleaved stereo (`f32` bits).
    samples: Box<[AtomicU32]>,
    capacity: u64,
    /// Frames written since it opened.
    written: AtomicU64,
    /// Of those, frames of blocks that weren't silent: what was heard.
    heard: AtomicU64,
    /// `written` at the end of the last block that wasn't silent.
    sounded: AtomicU64,
    /// `written` when a reader last read.
    read: AtomicU64,
    dropped: AtomicU64,
}

/// A tap keeping `capacity` frames: its node, and its reader.
#[must_use]
pub fn live_tap(capacity: usize) -> (LiveTapProcessor, TapReader) {
    let capacity = capacity.max(1);
    let ring = Arc::new(Ring {
        samples: (0..capacity * 2).map(|_| AtomicU32::new(0)).collect(),
        capacity: capacity as u64,
        written: AtomicU64::new(0),
        heard: AtomicU64::new(0),
        sounded: AtomicU64::new(0),
        read: AtomicU64::new(0),
        dropped: AtomicU64::new(0),
    });
    (LiveTapProcessor(Arc::clone(&ring)), TapReader(ring))
}

/// The tap in the graph.
pub struct LiveTapProcessor(Arc<Ring>);

const PORTS: &[Port] = &[Port::input::<Audio>("in")];

impl Processor for LiveTapProcessor {
    fn name(&self) -> &'static str {
        "live tap"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block into the ring. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, _outputs: &mut Outputs<'_>) {
        let ring = &*self.0;
        let Some(input) = inputs.get::<Audio>(0) else { return };
        let frames = (block.frames as usize).min(input.frames());
        if frames == 0 || input.channels() == 0 {
            return;
        }
        let left = input.channel(0);
        let right = input.channel(input.channels().min(2) - 1);
        let start = ring.written.load(Ordering::Relaxed);
        let mut sound = false;
        for k in 0..frames {
            let at = ((start + k as u64) % ring.capacity) as usize * 2;
            let (l, r) = (left[k], right[k]);
            sound |= l != 0.0 || r != 0.0;
            ring.samples[at].store(l.to_bits(), Ordering::Relaxed);
            ring.samples[at + 1].store(r.to_bits(), Ordering::Relaxed);
        }
        let end = start + frames as u64;
        ring.written.store(end, Ordering::Release);
        if sound {
            ring.heard.fetch_add(frames as u64, Ordering::Relaxed);
            ring.sounded.store(end, Ordering::Relaxed);
        }
        // Frames no reader read before this block wrote over them.
        if end.saturating_sub(ring.read.load(Ordering::Relaxed)) > ring.capacity {
            ring.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// What a tap counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TapCounts {
    /// Frames it has taken in since it opened.
    pub written: u64,
    /// Of those, frames of blocks that weren't silent.
    pub heard: u64,
    /// Frames since the last block that wasn't silent (`written` if none was).
    pub since_sound: u64,
    /// Blocks that wrote over frames no reader had read.
    pub dropped_blocks: u64,
}

/// The control side's end of a tap.
#[derive(Clone)]
pub struct TapReader(Arc<Ring>);

impl TapReader {
    /// The frames it keeps at most.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.0.capacity as usize
    }

    #[must_use]
    pub fn counts(&self) -> TapCounts {
        let ring = &*self.0;
        let written = ring.written.load(Ordering::Acquire);
        let sounded = ring.sounded.load(Ordering::Relaxed);
        TapCounts {
            written,
            heard: ring.heard.load(Ordering::Relaxed),
            since_sound: if ring.heard.load(Ordering::Relaxed) == 0 {
                written
            } else {
                written.saturating_sub(sounded)
            },
            dropped_blocks: ring.dropped.load(Ordering::Relaxed),
        }
    }

    /// Its last `frames` frames (at most what it keeps and has taken in),
    /// interleaved stereo, oldest first. Never waits on the node: frames
    /// it wrote over while they were copied are left out.
    #[must_use]
    pub fn last(&self, frames: usize) -> Vec<f32> {
        let ring = &*self.0;
        let before = ring.written.load(Ordering::Acquire);
        let wanted = (frames as u64).min(ring.capacity).min(before);
        let from = before - wanted;
        let mut out = Vec::with_capacity(wanted as usize * 2);
        for frame in from..before {
            let at = (frame % ring.capacity) as usize * 2;
            out.push(f32::from_bits(ring.samples[at].load(Ordering::Relaxed)));
            out.push(f32::from_bits(ring.samples[at + 1].load(Ordering::Relaxed)));
        }
        let after = ring.written.load(Ordering::Acquire);
        // Frames before `after - capacity` may have been written over.
        let torn = (after.saturating_sub(ring.capacity)).saturating_sub(from).min(wanted);
        ring.read.fetch_max(before, Ordering::Relaxed);
        out.split_off(torn as usize * 2)
    }
}

#[cfg(test)]
mod tests;
