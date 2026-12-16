//! Where a track's pictures go: the graph's video outlet for that track, a
//! processor that keeps the last few frames it was sent, each stamped with
//! the clock frame it's for, so a display can ask which frame shows at the
//! moment it's drawing ([`Showing::at`]).
//!
//! **The rule.** A display asks with the clock frame being *heard* now:
//! what the audio clock says has reached the listener (the device's frames
//! played, less its output latency). The outlet stamps each frame with the
//! clock frame of the block's sample it starts on (`block.start + offset`),
//! the same clock the audio is rendered on; so the frame shown is the one
//! whose stamp is the latest at or before what is heard. Rendered ahead
//! (a sound card's buffer, the render-ahead), a frame waits in the ring
//! until it's heard. Offline there's nothing in between: the offset is 0.
//!
//! Not graph-aligned: the outlet is a processor, not one of the graph's
//! aligned outlets, so a track whose effects add latency would show its
//! picture that much before its sound. (Video has no effects yet.)
//!
//! The graph thread writes, a display reads: no lock, no wait, nothing
//! allocated after it's made.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use processor::{Inputs, Outputs, Port, Processor};
use time::Block;
use video::{FrameHandle, Video};

/// Frames the ring keeps: enough for what's rendered ahead of what's heard
/// (half a second at 60 fps).
pub const KEPT: usize = 32;

const NONE: u64 = u64::MAX;

struct Ring {
    /// Each kept frame's clock frame and handle. A slot being written holds
    /// no handle (`NONE`) until its stamp is in.
    stamps: Box<[AtomicU64]>,
    frames: Box<[AtomicU64]>,
    /// How many frames were ever sent: the next slot is `sent % KEPT`.
    sent: AtomicU64,
}

/// What a display reads: the frames a track's outlet was sent.
#[derive(Clone)]
pub struct Showing {
    ring: Arc<Ring>,
}

impl std::fmt::Debug for Showing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Showing").field("sent", &self.sent()).finish()
    }
}

impl Showing {
    /// The frame in effect at clock frame `heard`: the latest sent with a
    /// stamp at or before it. `None` before any was.
    pub fn at(&self, heard: u64) -> Option<FrameHandle> {
        let sent = self.ring.sent.load(Ordering::Acquire);
        let kept = sent.min(KEPT as u64);
        // Newest first: the first at or before `heard`.
        (1..=kept).find_map(|back| {
            let slot = ((sent - back) % KEPT as u64) as usize;
            let stamp = self.ring.stamps[slot].load(Ordering::Acquire);
            let frame = self.ring.frames[slot].load(Ordering::Acquire);
            // Written over since `sent` was read: newer than asked for.
            if self.ring.sent.load(Ordering::Acquire) > sent + KEPT as u64 - back || frame == NONE {
                return None;
            }
            (stamp <= heard).then_some(FrameHandle(frame as u32))
        })
    }

    /// The newest frame sent, whatever it's stamped.
    pub fn latest(&self) -> Option<FrameHandle> {
        self.at(u64::MAX)
    }

    /// How many frames it has been sent.
    pub fn sent(&self) -> u64 {
        self.ring.sent.load(Ordering::Relaxed)
    }
}

/// The outlet's processor, for the graph.
pub struct VideoOutlet {
    ring: Arc<Ring>,
}

const PORTS: &[Port] = &[Port::input::<Video>("in")];

impl VideoOutlet {
    /// An outlet and what a display reads from it.
    pub fn pair() -> (Showing, VideoOutlet) {
        let ring = Arc::new(Ring {
            stamps: (0..KEPT).map(|_| AtomicU64::new(0)).collect(),
            frames: (0..KEPT).map(|_| AtomicU64::new(NONE)).collect(),
            sent: AtomicU64::new(0),
        });
        (Showing { ring: ring.clone() }, VideoOutlet { ring })
    }
}

impl Processor for VideoOutlet {
    fn name(&self) -> &'static str {
        "video outlet"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// Each frame sent, stamped and kept. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, _: &mut Outputs<'_>) {
        let Some(frames) = inputs.get::<Video>(0) else { return };
        for event in frames.as_slice() {
            let sent = self.ring.sent.load(Ordering::Relaxed);
            let slot = (sent % KEPT as u64) as usize;
            self.ring.frames[slot].store(NONE, Ordering::Release);
            self.ring.stamps[slot].store(block.start + u64::from(event.offset), Ordering::Release);
            self.ring.frames[slot].store(u64::from(event.frame.0), Ordering::Release);
            self.ring.sent.store(sent + 1, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests;
