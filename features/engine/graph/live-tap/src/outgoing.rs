//! What leaves the engine, copied for whoever sends it on: the finished
//! mix as the device is handed it, each frame with its place in the song.
//!
//! Made together by [`outgoing`], off the audio thread:
//! - [`OutgoingTap`], held by the device's callback. Closed (no
//!   [`OutgoingReader`] is alive) a block is one load. Open, it copies the
//!   first two channels to a ring that overwrites and the transport's own
//!   events beside them. It never waits, allocates or frees, and doesn't
//!   know how many read, how fast, or whether they're still there.
//! - [`Outgoing`], for the control side: opens readers.
//! - [`OutgoingReader`], one per listener, each with its own place in the
//!   ring: a slow one is told how many frames it missed ([`Taken::missed`])
//!   and costs the others nothing.
//!
//! **Which frame is where in the song.** Sound leaves the graph its latency
//! after the transport passed it, so a frame's place is the transport's
//! event that many frames back. The events are written as the transport
//! made them, on the device's clock, with the latency of the graph that
//! block; the reader looks a frame up in them ([`Mark::at`]), so a locate, a
//! loop's end or a stop lands on the very frame it's heard on. Subtracting
//! the latency from the playhead would be wrong for that long after each.

use std::sync::{
    Arc,
    atomic::{AtomicU32, AtomicU64, Ordering},
};

use audio::AudioBuffer;
use time::Block;
use transport::TimelineEvent;

/// The changes of place kept: a reader hears of each within the ring's
/// seconds, and nobody makes a thousand a second.
pub(crate) const EVENTS_KEPT: usize = 4_096;

/// Where the song is from one frame of the device's clock on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    /// The device's frame it's heard from.
    pub clock: u64,
    /// The song's sample on that frame, and how far past it.
    pub position: f64,
    /// Samples of the song a frame; 0 when stopped.
    pub rate: f64,
}

impl Mark {
    /// The song's place on the device's frame `clock`, at or after this mark.
    #[must_use]
    pub fn at(&self, clock: u64) -> Mark {
        let on = clock.saturating_sub(self.clock) as f64;
        Mark {
            clock,
            position: self.position + on * self.rate,
            rate: self.rate,
        }
    }

    #[must_use]
    pub fn playing(&self) -> bool {
        self.rate != 0.0
    }
}

/// One event as it crosses: when, where, how fast.
struct EventSlot {
    clock: AtomicU64,
    position: AtomicU64,
    rate: AtomicU64,
}

struct Ring {
    /// `capacity` frames, interleaved stereo (`f32` bits).
    samples: Box<[AtomicU32]>,
    capacity: u64,
    /// The device's frame after the last one written.
    end: AtomicU64,
    /// The device's frame the ring was last opened or restarted on.
    begun: AtomicU64,
    /// About to be overwritten up to here: a reader keeps only what it
    /// copied before this passed.
    claimed: AtomicU64,
    events: Box<[EventSlot]>,
    /// Events written, and about to be.
    events_end: AtomicU64,
    events_claimed: AtomicU64,
    /// Readers alive.
    readers: AtomicU32,
}

/// The tap for the device's callback, keeping `frames` frames for its
/// readers, and the end that opens them.
#[must_use]
pub fn outgoing(frames: usize) -> (OutgoingTap, Outgoing) {
    let capacity = frames.max(1);
    let ring = Arc::new(Ring {
        samples: (0..capacity * 2).map(|_| AtomicU32::new(0)).collect(),
        capacity: capacity as u64,
        end: AtomicU64::new(0),
        begun: AtomicU64::new(0),
        claimed: AtomicU64::new(0),
        events: (0..EVENTS_KEPT)
            .map(|_| EventSlot {
                clock: AtomicU64::new(0),
                position: AtomicU64::new(0),
                rate: AtomicU64::new(0),
            })
            .collect(),
        events_end: AtomicU64::new(0),
        events_claimed: AtomicU64::new(0),
        readers: AtomicU32::new(0),
    });
    (
        OutgoingTap {
            ring: Arc::clone(&ring),
            open: false,
            last: None,
        },
        Outgoing(ring),
    )
}

/// The callback's end.
pub struct OutgoingTap {
    ring: Arc<Ring>,
    /// Whether the last block was written.
    open: bool,
    /// The last mark written: one that only says what follows from it isn't.
    last: Option<Mark>,
}

impl OutgoingTap {
    /// One block as the device is handed it (`out`, its first two channels;
    /// a mono one on both sides), what the transport said during it, and how
    /// far behind the transport the sound is. Real-time safe.
    pub fn push<'a>(&mut self, block: &Block, out: &AudioBuffer, timeline: impl IntoIterator<Item = &'a TimelineEvent>, latency: u32) {
        let ring = &*self.ring;
        if ring.readers.load(Ordering::Acquire) == 0 {
            self.open = false;
            return;
        }
        let frames = (block.frames as usize).min(out.frames());
        if frames == 0 || out.channels() == 0 {
            return;
        }
        if !self.open || ring.end.load(Ordering::Relaxed) != block.start {
            // Opened, or the device's clock jumped: nothing before counts.
            self.open = true;
            self.last = None;
            ring.begun.store(block.start, Ordering::Release);
        }
        for event in timeline {
            let mark = Mark {
                clock: block.start + u64::from(event.offset) + u64::from(latency),
                position: event.exact(),
                rate: if event.playing { event.rate } else { 0.0 },
            };
            // The transport says where it is every block; only what the last
            // mark doesn't already say is kept.
            if self.last.is_some_and(|last| {
                last.rate == mark.rate && last.clock <= mark.clock && (last.at(mark.clock).position - mark.position).abs() < 1e-6
            }) {
                continue;
            }
            self.last = Some(mark);
            let n = ring.events_end.load(Ordering::Relaxed);
            ring.events_claimed.store(n + 1, Ordering::Relaxed);
            std::sync::atomic::fence(Ordering::Release);
            let slot = &ring.events[(n % EVENTS_KEPT as u64) as usize];
            slot.clock.store(mark.clock, Ordering::Relaxed);
            slot.position.store(mark.position.to_bits(), Ordering::Relaxed);
            slot.rate.store(mark.rate.to_bits(), Ordering::Relaxed);
            ring.events_end.store(n + 1, Ordering::Release);
        }
        let left = out.channel(0);
        let right = out.channel(out.channels().min(2) - 1);
        let end = block.start + frames as u64;
        ring.claimed.store(end, Ordering::Relaxed);
        std::sync::atomic::fence(Ordering::Release);
        for (k, (l, r)) in left[..frames].iter().zip(&right[..frames]).enumerate() {
            let at = ((block.start + k as u64) % ring.capacity) as usize * 2;
            ring.samples[at].store(l.to_bits(), Ordering::Relaxed);
            ring.samples[at + 1].store(r.to_bits(), Ordering::Relaxed);
        }
        ring.end.store(end, Ordering::Release);
    }
}

/// The control side: opens readers.
#[derive(Clone)]
pub struct Outgoing(Arc<Ring>);

impl Outgoing {
    /// A temporary device writing to the same listeners. The caller must
    /// silence the original tap before using this one and stop this one
    /// before resuming the original. Its clock starts at the last frame.
    #[must_use]
    pub fn replacement(&self) -> OutgoingTap {
        OutgoingTap {
            ring: self.0.clone(),
            open: false,
            last: None,
        }
    }

    /// The first frame after what listeners have already been given.
    pub fn end_frame(&self) -> u64 {
        self.0.end.load(Ordering::Acquire)
    }

    /// A reader from now on: the tap opens with the first and closes with
    /// the last.
    #[must_use]
    pub fn read(&self) -> OutgoingReader {
        self.read_from(0, 0)
    }

    /// A reader from `back` frames ago, or as many as the ring still has of
    /// what another reader kept the tap open for; from none before the
    /// device's frame `since`, unless its clock hasn't got there.
    #[must_use]
    pub fn read_from(&self, back: u64, since: u64) -> OutgoingReader {
        let open = self.0.readers.fetch_add(1, Ordering::AcqRel) > 0;
        let end = self.0.end.load(Ordering::Acquire);
        // What an earlier reader left in a closed ring is nobody's. An eighth
        // of the ring is about to be written over.
        let kept = if open { self.0.capacity - self.0.capacity / 8 } else { 0 };
        let since = if since > end { 0 } else { since };
        OutgoingReader {
            next: end.saturating_sub(back.min(kept)).max(since),
            fresh: true,
            ring: Arc::clone(&self.0),
            events: 0,
            ahead: Vec::new(),
            mark: None,
        }
    }

    /// How many readers there are.
    #[must_use]
    pub fn readers(&self) -> u32 {
        self.0.readers.load(Ordering::Relaxed)
    }
}

/// A run of frames taken by [`OutgoingReader::take`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Taken {
    /// The device's frame the first is.
    pub clock: u64,
    /// Interleaved stereo, exactly as the device was handed them.
    pub samples: Vec<f32>,
    /// Where the song is: from the first frame, and at each change inside.
    /// Empty until the transport has been heard from.
    pub marks: Vec<Mark>,
    /// Frames this reader was too late for, just before these.
    pub missed: u64,
}

/// One listener's end.
pub struct OutgoingReader {
    ring: Arc<Ring>,
    /// The device's frame it takes next.
    next: u64,
    /// Nothing taken yet: what came before isn't missed.
    fresh: bool,
    /// The event it reads next.
    events: u64,
    /// Events read whose frames aren't taken yet.
    ahead: Vec<Mark>,
    /// The mark that holds where it is.
    mark: Option<Mark>,
}

impl OutgoingReader {
    /// The next `frames` frames, or `None` when there aren't that many yet.
    /// Never waits on the callback.
    pub fn take(&mut self, frames: usize) -> Option<Taken> {
        let ring = Arc::clone(&self.ring);
        let (frames, capacity) = (frames as u64, ring.capacity);
        let mut missed = 0;
        loop {
            let end = ring.end.load(Ordering::Acquire);
            let begun = ring.begun.load(Ordering::Acquire);
            // Opened since, or the device's clock jumped, either way.
            if self.next < begun || self.next > end {
                missed += begun.saturating_sub(self.next);
                self.next = begun;
            }
            let from = self.next;
            if frames == 0 || frames > capacity || end < from + frames {
                return None;
            }
            // Room for the callback to go on writing while this copies.
            let oldest = end.saturating_sub(capacity);
            if from < oldest {
                missed += oldest - from;
                self.next = oldest;
                continue;
            }
            let mut samples = Vec::with_capacity(frames as usize * 2);
            for frame in from..from + frames {
                let at = (frame % capacity) as usize * 2;
                samples.push(f32::from_bits(ring.samples[at].load(Ordering::Relaxed)));
                samples.push(f32::from_bits(ring.samples[at + 1].load(Ordering::Relaxed)));
            }
            std::sync::atomic::fence(Ordering::Acquire);
            let claimed = ring.claimed.load(Ordering::Relaxed);
            if from + capacity < claimed || ring.begun.load(Ordering::Relaxed) != begun {
                // Written over while it was copied.
                let kept = claimed.saturating_sub(capacity).max(from);
                missed += kept - from;
                self.next = kept;
                continue;
            }
            self.next = from + frames;
            if std::mem::take(&mut self.fresh) {
                missed = 0;
            }
            return Some(Taken {
                clock: from,
                samples,
                marks: self.marks(from, frames),
                missed,
            });
        }
    }

    /// Where the song is over `frames` frames from `from`.
    fn marks(&mut self, from: u64, frames: u64) -> Vec<Mark> {
        self.read_events();
        let end = from + frames;
        // Marks are heard in the order they were made: one that lands before
        // an earlier one's frame (the latency shrank) replaces it.
        let due = self.ahead.partition_point(|mark| mark.clock <= from);
        if let Some(mark) = self.ahead.drain(..due).next_back() {
            self.mark = Some(mark);
        }
        let mut marks: Vec<Mark> = self.mark.iter().map(|mark| mark.at(from)).collect();
        let inside = self.ahead.partition_point(|mark| mark.clock < end);
        marks.extend(self.ahead.drain(..inside));
        self.mark = marks.last().copied().or(self.mark);
        marks
    }

    fn read_events(&mut self) {
        let ring = &*self.ring;
        let kept = EVENTS_KEPT as u64;
        loop {
            let end = ring.events_end.load(Ordering::Acquire);
            self.events = self.events.max(end.saturating_sub(kept));
            if self.events >= end {
                return;
            }
            let slot = &ring.events[(self.events % kept) as usize];
            let mark = Mark {
                clock: slot.clock.load(Ordering::Relaxed),
                position: f64::from_bits(slot.position.load(Ordering::Relaxed)),
                rate: f64::from_bits(slot.rate.load(Ordering::Relaxed)),
            };
            std::sync::atomic::fence(Ordering::Acquire);
            if ring.events_claimed.load(Ordering::Relaxed) > self.events + kept {
                continue;
            }
            self.events += 1;
            let later = self.ahead.partition_point(|earlier| earlier.clock < mark.clock);
            self.ahead.truncate(later);
            self.ahead.push(mark);
        }
    }
}

impl Drop for OutgoingReader {
    fn drop(&mut self) {
        self.ring.readers.fetch_sub(1, Ordering::AcqRel);
    }
}
