//! Media read while it plays: a [`Window`] onto a long file, kept filled
//! ahead of where it's played from by a reader on another thread, and read
//! by the real-time thread without waiting, locking or allocating.
//!
//! Old Studio's design, ported: it mapped a WAV file and had a thread
//! touch the pages a few seconds ahead of the playhead (a page the kernel
//! hadn't read yet was a ~14 ms fault inside the callback, measured), and
//! streamed proxies as chunks decoded near the playhead, silent where a
//! chunk wasn't there yet, the player saying where it read
//! ([`Window::want`]). Here a fault can't happen on the audio thread: what
//! it reads is in memory or it isn't, and it knows which.
//!
//! A window holds:
//! - **the head**: the first frames of the clip it plays, read when it's
//!   opened, so a play from the clip's start (a locate to before it, a loop
//!   back to it) finds them whatever the reader is doing;
//! - **the ring**: a fixed number of frames past where the clip is being
//!   played, refilled from where the player last wanted, keeping some
//!   behind it (a short loop goes back into it).
//!
//! One writer (the reader thread, [`Window::fill`]) and any number of
//! readers. The ring holds frames `start..end`; frame `f` sits in slot
//! `f % capacity`. Before the writer overwrites a slot it moves `start`
//! past the frame that was there, then a release fence, then the samples;
//! a reader reads the samples, an acquire fence, then `start` again: if
//! the frame it read has gone below `start`, what it read may be the new
//! frame's, and the read doesn't count. A locate somewhere the ring isn't
//! starts it again there, under a new generation, which a reader checks
//! the same way. Every sample is an `AtomicU32` (its bits), so none of
//! this needs `unsafe`.

use alloc::{boxed::Box, vec, vec::Vec};
use core::{
    fmt,
    sync::atomic::{AtomicU32, AtomicU64, Ordering, fence},
};

use crate::MediaInfo;

/// Where a window's frames come from: a file, read on the reader's thread.
pub trait Frames: Send {
    fn channels(&self) -> usize;

    /// Its own rate, Hz.
    fn rate(&self) -> u32;

    /// How many frames there are.
    fn frames(&self) -> u64;

    /// Frames from `from` on, interleaved, into `into` (a whole number of
    /// frames long); how many it read: fewer at the end, none on an error.
    fn read(&mut self, from: u64, into: &mut [f32]) -> usize;
}

/// How big a window is, in frames at the engine's rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    /// The head: read when it opens, from the clip's first frame.
    pub head: u64,
    /// The ring's frames: how far ahead of the playhead it reads, with
    /// what it keeps behind.
    pub ring: u64,
    /// Kept behind where the player wants, of the ring's frames.
    pub behind: u64,
}

impl Shape {
    /// One second of head, four of ring with one of them kept behind:
    /// three seconds ahead (old Studio warmed three seconds ahead too).
    pub const fn seconds(rate: u32) -> Shape {
        let rate = rate as u64;
        Shape {
            head: rate,
            ring: 4 * rate,
            behind: rate,
        }
    }
}

/// A clip's window onto its media. See the module's notes.
pub struct Window {
    info: MediaInfo,
    channels: usize,
    head_from: u64,
    head_end: u64,
    /// Frames `head_from..head_end`, interleaved: written before the
    /// window is shared, never after.
    head: Box<[f32]>,
    capacity: u64,
    behind: u64,
    /// `capacity` frames, interleaved, each sample's bits.
    ring: Box<[AtomicU32]>,
    start: AtomicU64,
    end: AtomicU64,
    generation: AtomicU64,
    wanted: AtomicU64,
    underruns: AtomicU64,
}

impl fmt::Debug for Window {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Window")
            .field("info", &self.info)
            .field("head", &(self.head_from..self.head_end))
            .field("ring", &(self.start.load(Ordering::Relaxed)..self.end.load(Ordering::Relaxed)))
            .field("wanted", &self.wanted.load(Ordering::Relaxed))
            .field("underruns", &self.underruns.load(Ordering::Relaxed))
            .finish()
    }
}

impl Window {
    /// A window onto `source` (described by `info`) for a clip that starts
    /// at its frame `from`: its head read now, its ring empty, wanting
    /// `from`. On the control side: it reads and allocates.
    pub fn open(info: MediaInfo, source: &mut dyn Frames, from: u64, shape: Shape) -> Window {
        let channels = source.channels().max(1);
        let frames = info.frames.min(source.frames());
        let head_from = from.min(frames);
        let wanted_head = shape.head.min(frames - head_from);
        let mut head = vec![0.0; wanted_head as usize * channels];
        let read = read_all(source, head_from, &mut head, channels);
        head.truncate(read * channels);
        let head_end = head_from + read as u64;
        let capacity = shape.ring.max(1);
        let ring = (0..capacity as usize * channels).map(|_| AtomicU32::new(0)).collect();
        Window {
            info: MediaInfo { frames, ..info },
            channels,
            head_from,
            head_end,
            head: head.into_boxed_slice(),
            capacity,
            behind: shape.behind.min(capacity / 2),
            ring,
            start: AtomicU64::new(head_end),
            end: AtomicU64::new(head_end),
            generation: AtomicU64::new(0),
            wanted: AtomicU64::new(head_from),
            underruns: AtomicU64::new(0),
        }
    }

    pub fn info(&self) -> MediaInfo {
        self.info
    }

    pub fn channel_count(&self) -> usize {
        self.channels
    }

    pub fn frames(&self) -> usize {
        self.info.frames as usize
    }

    /// The player reads from `frame` now (or will next): where the reader
    /// fills from. Real-time safe.
    pub fn want(&self, frame: u64) {
        self.wanted.store(frame, Ordering::Relaxed);
    }

    /// Frames `from..until` to read, if all of them are here (frames past
    /// the media's end need nothing: they're silence). Real-time safe.
    /// Check [`Reading::kept`] after reading.
    pub fn read(&self, from: u64, until: u64) -> Option<Reading<'_>> {
        let until = until.min(self.info.frames);
        let generation = self.generation.load(Ordering::Acquire);
        let end = self.end.load(Ordering::Acquire);
        let start = self.start.load(Ordering::Relaxed);
        let from = if (self.head_from..self.head_end).contains(&from) { self.head_end } else { from };
        if from >= until {
            // All of it in the head, or past the end.
            return Some(Reading { window: self, from: u64::MAX, generation: None });
        }
        (start <= from && until <= end).then_some(Reading {
            window: self,
            from,
            generation: Some(generation),
        })
    }

    /// Count a block this window couldn't play (what it needed wasn't
    /// read yet). Real-time safe.
    pub fn missed(&self) {
        self.underruns.fetch_add(1, Ordering::Relaxed);
    }

    /// Blocks it couldn't play, since it opened.
    pub fn underruns(&self) -> u64 {
        self.underruns.load(Ordering::Relaxed)
    }

    /// Frame `frame`'s sample on `channel`, from the head or the ring.
    fn sample(&self, frame: u64, channel: usize) -> f32 {
        let channel = channel.min(self.channels - 1);
        if (self.head_from..self.head_end).contains(&frame) {
            return self.head[(frame - self.head_from) as usize * self.channels + channel];
        }
        let slot = (frame % self.capacity) as usize * self.channels + channel;
        f32::from_bits(self.ring[slot].load(Ordering::Relaxed))
    }

    /// Read toward where the player wants, at most `most` frames, through
    /// `scratch` (a whole number of frames long). The reader thread's: it
    /// reads `source`, which may be slow. How many frames it read.
    pub fn fill(&self, source: &mut dyn Frames, scratch: &mut Vec<f32>, most: u64) -> u64 {
        let frames = self.info.frames;
        let wanted = self.wanted.load(Ordering::Relaxed).min(frames);
        let target = if (self.head_from..self.head_end).contains(&wanted) { self.head_end } else { wanted };
        let (mut start, end) = (self.start.load(Ordering::Relaxed), self.end.load(Ordering::Relaxed));
        let end = if target < start || target > end {
            // Somewhere the ring isn't: start again there.
            self.start.store(target, Ordering::Relaxed);
            self.end.store(target, Ordering::Relaxed);
            self.generation.fetch_add(1, Ordering::Release);
            start = target;
            target
        } else {
            end
        };
        let limit = frames.min(start.max(target.saturating_sub(self.behind)) + self.capacity);
        if end >= limit {
            return 0;
        }
        let count = (limit - end).min(most.max(1)) as usize;
        scratch.resize(count * self.channels, 0.0);
        let read = source.read(end, &mut scratch[..count * self.channels]).min(count);
        if read == 0 {
            return 0;
        }
        let new_end = end + read as u64;
        let new_start = start.max(new_end.saturating_sub(self.capacity));
        if new_start > start {
            self.start.store(new_start, Ordering::Relaxed);
        }
        fence(Ordering::Release);
        for (k, frame) in scratch[..read * self.channels].chunks_exact(self.channels).enumerate() {
            let slot = ((end + k as u64) % self.capacity) as usize * self.channels;
            for (into, sample) in self.ring[slot..slot + self.channels].iter().zip(frame) {
                into.store(sample.to_bits(), Ordering::Relaxed);
            }
        }
        self.end.store(new_end, Ordering::Release);
        read as u64
    }
}

/// A read in progress: samples, then whether they held.
pub struct Reading<'a> {
    window: &'a Window,
    /// The first frame the ring had to hold, and its generation then:
    /// none when the ring wasn't needed.
    from: u64,
    generation: Option<u64>,
}

impl Reading<'_> {
    /// Frame `frame`'s sample on `channel` (the last channel past it).
    pub fn sample(&self, frame: u64, channel: usize) -> f32 {
        self.window.sample(frame, channel)
    }

    /// Whether what was read was still there afterwards: nothing in the
    /// ring was overwritten under it, and it wasn't started again.
    pub fn kept(self) -> bool {
        let Some(generation) = self.generation else { return true };
        fence(Ordering::Acquire);
        let window = self.window;
        window.generation.load(Ordering::Relaxed) == generation && window.start.load(Ordering::Relaxed) <= self.from
    }
}

/// Frames held in memory, a channel each: what a decoded file gives as
/// [`Frames`] (and a test's media).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Planar {
    pub rate: u32,
    pub channels: Vec<Vec<f32>>,
}

impl Frames for Planar {
    fn channels(&self) -> usize {
        self.channels.len()
    }

    fn rate(&self) -> u32 {
        self.rate
    }

    fn frames(&self) -> u64 {
        self.channels.iter().map(Vec::len).min().unwrap_or(0) as u64
    }

    fn read(&mut self, from: u64, into: &mut [f32]) -> usize {
        let count = self.channels.len().max(1);
        let Ok(from) = usize::try_from(from) else { return 0 };
        let frames = (into.len() / count).min((self.frames() as usize).saturating_sub(from));
        for (k, frame) in into[..frames * count].chunks_exact_mut(count).enumerate() {
            for (sample, channel) in frame.iter_mut().zip(&self.channels) {
                *sample = channel[from + k];
            }
        }
        frames
    }
}

/// Read `into` full from `from`, as far as the source goes; frames read.
fn read_all(source: &mut dyn Frames, from: u64, into: &mut [f32], channels: usize) -> usize {
    let mut read = 0;
    while read * channels < into.len() {
        let got = source.read(from + read as u64, &mut into[read * channels..]);
        if got == 0 {
            break;
        }
        read += got;
    }
    read
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ramp: frame `n` is `n` on channel 0 and `-n` on channel 1.
    struct Ramp(u64);

    impl Frames for Ramp {
        fn channels(&self) -> usize {
            2
        }
        fn rate(&self) -> u32 {
            100
        }
        fn frames(&self) -> u64 {
            self.0
        }
        fn read(&mut self, from: u64, into: &mut [f32]) -> usize {
            let count = (into.len() / 2).min(self.0.saturating_sub(from) as usize);
            for k in 0..count {
                let n = (from + k as u64) as f32;
                into[2 * k] = n;
                into[2 * k + 1] = -n;
            }
            count
        }
    }

    fn info(frames: u64) -> MediaInfo {
        MediaInfo {
            source_rate: 100,
            rate: 100,
            channels: 2,
            frames,
        }
    }

    const SHAPE: Shape = Shape { head: 10, ring: 40, behind: 10 };

    fn all_there(window: &Window, from: u64, until: u64) -> bool {
        let Some(reading) = window.read(from, until) else { return false };
        let right = (from..until.min(window.info.frames)).all(|f| reading.sample(f, 0) == f as f32 && reading.sample(f, 1) == -(f as f32));
        right && reading.kept()
    }

    #[test]
    fn the_head_is_there_when_it_opens_and_the_ring_fills_behind_it() {
        let mut source = Ramp(1_000);
        let window = Window::open(info(1_000), &mut source, 100, SHAPE);
        assert!(all_there(&window, 100, 110), "the head");
        assert!(window.read(100, 111).is_none(), "nothing past it yet");
        let mut scratch = Vec::new();
        assert_eq!(window.fill(&mut source, &mut scratch, 1_000), 40, "the whole ring, from the head's end");
        assert!(all_there(&window, 100, 150));
        assert_eq!(window.fill(&mut source, &mut scratch, 1_000), 0, "full while the player is at the head");
    }

    #[test]
    fn the_ring_moves_with_the_player_keeping_some_behind() {
        let mut source = Ramp(1_000);
        let window = Window::open(info(1_000), &mut source, 0, SHAPE);
        let mut scratch = Vec::new();
        for at in (0..900).step_by(7) {
            window.want(at);
            while window.fill(&mut source, &mut scratch, 5) > 0 {}
            assert!(all_there(&window, at, at + 25), "at {at}");
            if at >= 20 {
                assert!(all_there(&window, at - 10, at), "kept behind at {at}");
            }
        }
    }

    #[test]
    fn a_locate_elsewhere_starts_the_ring_again_and_an_old_read_doesnt_hold() {
        let mut source = Ramp(1_000);
        let window = Window::open(info(1_000), &mut source, 0, SHAPE);
        let mut scratch = Vec::new();
        window.fill(&mut source, &mut scratch, 1_000);
        let before = window.read(20, 30).expect("there");
        window.want(500);
        window.fill(&mut source, &mut scratch, 5);
        assert!(!before.kept(), "a read across the locate");
        assert!(all_there(&window, 500, 505));
        assert!(window.read(500, 506).is_none());
        // Back to the clip's start: the head is there, the ring starts again
        // after it.
        window.want(3);
        assert!(all_there(&window, 3, 10));
        window.fill(&mut source, &mut scratch, 1_000);
        assert!(all_there(&window, 3, 50));
    }

    #[test]
    fn an_overwritten_read_doesnt_hold_and_the_end_needs_nothing() {
        let mut source = Ramp(100);
        let window = Window::open(info(100), &mut source, 0, SHAPE);
        let mut scratch = Vec::new();
        window.fill(&mut source, &mut scratch, 1_000);
        let early = window.read(12, 20).expect("there");
        window.want(45);
        window.fill(&mut source, &mut scratch, 1_000);
        assert!(!early.kept(), "frames 12.. were overwritten by 52..");
        window.want(95);
        window.fill(&mut source, &mut scratch, 1_000);
        assert!(all_there(&window, 95, 130), "past the end is silence, needing nothing");
        window.missed();
        assert_eq!(window.underruns(), 1);
    }
}
