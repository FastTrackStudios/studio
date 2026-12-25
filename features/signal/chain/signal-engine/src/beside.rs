//! Sound played beside the rack: a song rendered ahead on a thread of its
//! own ([`Filler`]), added to the rigs' in the sound card's callback
//! ([`Beside::add`]). A song that comes late, or not at all, is silence for
//! as long; what the rigs play is never touched, waited for or allocated for.

use std::sync::Arc;
use std::sync::atomic::{
    AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};

/// How long the sound takes to come in, and to go where it's cut, frames.
const FADE: f32 = 240.0;

/// What both ends say to each other, in frames since the ring was made.
#[derive(Debug, Default)]
struct Counts {
    /// Taken by the callback.
    taken: AtomicU64,
    /// Everything before here isn't wanted any more.
    cut: AtomicU64,
}

/// The song's end: rendered ahead into the ring, off the callback.
pub struct Filler {
    ring: rtrb::Producer<[f32; 2]>,
    counts: Arc<Counts>,
    put: u64,
    rate: u32,
}

/// The callback's end.
pub struct Beside {
    ring: rtrb::Consumer<[f32; 2]>,
    counts: Arc<Counts>,
    taken: u64,
    gain: f32,
}

/// How far the callback has played the ring.
#[derive(Debug, Clone)]
pub struct Played(Arc<Counts>);

/// A ring holding `ahead` frames at `rate`.
#[must_use]
pub fn beside(rate: u32, ahead: usize) -> (Filler, Beside) {
    let (put, take) = rtrb::RingBuffer::new(ahead);
    let counts = Arc::<Counts>::default();
    let filler = Filler {
        ring: put,
        counts: counts.clone(),
        put: 0,
        rate,
    };
    let beside = Beside {
        ring: take,
        counts,
        taken: 0,
        gain: 0.0,
    };
    (filler, beside)
}

impl Filler {
    /// The card's rate: what is put here is played at.
    #[must_use]
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Frames there's room for now.
    #[must_use]
    pub fn room(&self) -> usize {
        self.ring.slots()
    }

    /// Whether the card this fed is closed.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.ring.is_abandoned()
    }

    /// `samples` (interleaved stereo) after what is there; past the room there is, lost.
    pub fn put(&mut self, samples: &[f32]) {
        for frame in samples.chunks_exact(2) {
            if self.ring.push([frame[0], frame[1]]).is_err() {
                return;
            }
            self.put += 1;
        }
    }

    /// The frame put next, in [`Played::frames`]'s count.
    #[must_use]
    pub fn next(&self) -> u64 {
        self.put
    }

    /// What is there and not played yet is not played: the sound goes at once.
    pub fn cut(&mut self) {
        self.counts.cut.store(self.put, Release);
    }

    /// How far it's been played, for whoever shows where the song is.
    #[must_use]
    pub fn played(&self) -> Played {
        Played(self.counts.clone())
    }
}

impl Played {
    #[must_use]
    pub fn frames(&self) -> u64 {
        self.0.taken.load(Acquire)
    }
}

impl Beside {
    /// The song added to `left` and `right`, what there is of it. Real-time:
    /// no lock, no allocation, no waiting.
    pub fn add(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (left, right) in left.iter_mut().zip(right) {
            let cut = self.taken < self.counts.cut.load(Relaxed);
            if cut && self.gain <= 0.0 {
                self.drop_cut();
            }
            let Ok([l, r]) = self.ring.pop() else {
                // Nothing there: it comes in again as it came first.
                self.gain = 0.0;
                break;
            };
            self.taken += 1;
            // Cut, it goes; else it comes.
            let step = if self.taken <= self.counts.cut.load(Acquire) {
                -1.0 / FADE
            } else {
                1.0 / FADE
            };
            self.gain = (self.gain + step).clamp(0.0, 1.0);
            *left += l * self.gain;
            *right += r * self.gain;
        }
        self.counts.taken.store(self.taken, Release);
    }

    /// How many frames are there to be added.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.ring.slots()
    }

    /// What was cut and is still there, passed over at once.
    fn drop_cut(&mut self) {
        let unwanted = self.counts.cut.load(Acquire).saturating_sub(self.taken);
        let there = usize::try_from(unwanted).unwrap_or(usize::MAX).min(self.ring.slots());
        if let Ok(chunk) = self.ring.read_chunk(there) {
            chunk.commit_all();
            self.taken += there as u64;
        }
    }
}
