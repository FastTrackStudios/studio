//! Media read while it plays: a [`Window`] onto a long file, kept filled
//! ahead of where it's played from by a reader on another thread, and read
//! by the real-time thread without waiting, locking or allocating.
//!
//! Old Studio's design, ported: it mapped a WAV file and had a thread
//! touch the pages a few seconds ahead of the playhead (a page the kernel
//! hadn't read yet was a ~14 ms fault inside the callback, measured), and
//! streamed proxies as chunks decoded near the playhead, silent where a
//! chunk wasn't there yet, the player saying where it read
//! ([`Window::want`]). The live store can lock the prepared samples
//! in RAM so reading the window does not have to bring them back from swap.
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
//!
//! **Which way** ([`Way`]): a window's frames are its clip's content
//! positions before any wrap. A **looping** window reads the source at a
//! position modulo the media's length, so the seam where it starts again
//! is only more frames ahead, read before the player gets there. A
//! **reversed** window plays down from the clip's first (highest) frame:
//! its head is the frames just below and at that frame, and its reader
//! fills downward toward where the player wants, keeping some above it.
//! Before it overwrites a slot it moves `end` down past the frame that was
//! there (where a forward window moves `start` up), and a reader checks
//! `end` afterwards as it checks `start`.

use alloc::{boxed::Box, vec, vec::Vec};
use core::{
    fmt,
    sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering, fence},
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

    /// Minimum frames to buffer ahead, based on reads of the initial head.
    /// Consulted only when allocating a window on the control side.
    fn read_ahead(&self) -> u64 {
        0
    }
}

impl<F: Frames + ?Sized> Frames for alloc::boxed::Box<F> {
    fn channels(&self) -> usize {
        (**self).channels()
    }

    fn rate(&self) -> u32 {
        (**self).rate()
    }

    fn frames(&self) -> u64 {
        (**self).frames()
    }

    fn read(&mut self, from: u64, into: &mut [f32]) -> usize {
        (**self).read(from, into)
    }

    fn read_ahead(&self) -> u64 {
        (**self).read_ahead()
    }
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

    /// A [waiting](Window::waiting) window's, rendering offline: a 50 ms
    /// head and a second of ring, 200 ms of it behind (a tuned take asks for
    /// what a moved note reads a little before it's there). Its reads wait
    /// for the reader, so it needn't read far ahead; 800 ms is many blocks,
    /// even at four times the speed. A window per item of a long song adds up:
    /// [`seconds`](Shape::seconds)' came to 1 MB a channel, 3 GB over the
    /// Coco mix's 2,900 items.
    pub const fn offline(rate: u32) -> Shape {
        let rate = rate as u64;
        Shape {
            head: rate / 20,
            ring: rate,
            behind: rate / 5,
        }
    }
}

/// Which way a window's clip reads its media.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct Way {
    /// It plays down from its first frame.
    #[serde(default)]
    pub reversed: bool,
    /// It reads from the start again past the media's end.
    #[serde(default)]
    pub looped: bool,
}

impl Way {
    /// Forward, once: a plain clip's.
    pub const FORWARD: Way = Way {
        reversed: false,
        looped: false,
    };
}

/// A clip's window onto its media. See the module's notes.
pub struct Window {
    // Dropped before the sample arrays it protects.
    resident: Option<Box<dyn Send + Sync>>,
    info: MediaInfo,
    way: Way,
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
    /// The pass of [`offer`](Window::offer)s under way, and the nearest
    /// distance offered in it.
    offered: AtomicU64,
    offered_distance: AtomicU64,
    offered_frame: AtomicU64,
    /// Where a locate lands ([`Window::land`]).
    landing: Landing,
    /// Where the loop played round starts ([`Window::land_loop`]).
    looping: Landing,
    /// Its file was written over since: whoever plays it opens another.
    outdated: AtomicBool,
    /// How a reader of a window rendered offline waits for frames its
    /// reader hasn't read yet ([`Window::waiting`], [`Window::read_waiting`]);
    /// `None` playing, where a read never waits.
    rest: Option<fn()>,
    /// Its file opened again, at its rate, to read a landing from.
    file: Option<OpenFile>,
}

/// A window's file opened again; none while it's away.
type OpenFile = Box<dyn Fn() -> Option<Box<dyn Frames>> + Send + Sync>;

/// How many times [`Window::read_waiting`] rests before it gives up (the
/// reader stopped): with a rest of 100 µs, ten seconds.
pub const MOST_RESTS: u32 = 100_000;

/// Frames a landing holds: a quarter of a second at 48 kHz, longer than the
/// reader takes to reach a window after a locate.
pub const LANDING: u64 = 12_000;

/// [`LANDING`] frames read on the control side before the player gets
/// there, so the first blocks at a new place find them whatever the reader
/// is doing. Frames `from..end`; `generation` is odd while they are being
/// written.
struct Landing {
    samples: Box<[AtomicU32]>,
    from: AtomicU64,
    end: AtomicU64,
    generation: AtomicU64,
}

impl Landing {
    fn new(frames: u64, channels: usize) -> Landing {
        Landing {
            samples: (0..frames as usize * channels).map(|_| AtomicU32::new(0)).collect(),
            from: AtomicU64::new(0),
            end: AtomicU64::new(0),
            generation: AtomicU64::new(0),
        }
    }

    /// Its generation, if it holds all of `from..until`.
    fn holds(&self, from: u64, until: u64) -> Option<u64> {
        let generation = self.generation.load(Ordering::Acquire);
        (generation.is_multiple_of(2)
            && from < until
            && self.from.load(Ordering::Relaxed) <= from
            && until <= self.end.load(Ordering::Relaxed))
        .then_some(generation)
    }

    /// `samples`, frames of `channels` from `from`, in place of what it held.
    fn write(&self, from: u64, samples: &[f32], channels: usize) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        fence(Ordering::Release);
        for (into, sample) in self.samples.iter().zip(samples) {
            into.store(sample.to_bits(), Ordering::Relaxed);
        }
        self.from.store(from, Ordering::Relaxed);
        self.end.store(from + (samples.len() / channels) as u64, Ordering::Relaxed);
        self.generation.fetch_add(1, Ordering::Release);
    }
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
        Window::open_way(info, source, from, shape, Way::FORWARD)
    }

    /// [`Window::open`] for a clip read `way`: `from` its first frame as it
    /// plays (a reversed clip's highest; a looped clip's position before
    /// any wrap).
    pub fn open_way(info: MediaInfo, source: &mut dyn Frames, from: u64, shape: Shape, way: Way) -> Window {
        let channels = source.channels().max(1);
        let frames = info.frames.min(source.frames());
        let looped = way.looped && frames > 0;
        let (head_from, head_frames) = if way.reversed {
            let top = if looped {
                from.saturating_add(1)
            } else {
                from.saturating_add(1).min(frames)
            };
            let count = shape.head.min(top);
            (top - count, count)
        } else {
            let from = if looped { from } else { from.min(frames) };
            (from, if looped { shape.head } else { shape.head.min(frames - from) })
        };
        let mut head = vec![0.0; head_frames as usize * channels];
        let read = read_wrapping(source, head_from, &mut head, channels, frames, looped);
        head.truncate(read * channels);
        let head_end = head_from + read as u64;
        let behind = shape.behind.min(shape.ring / 2);
        let capacity = shape.ring.max(1).max(behind.saturating_add(source.read_ahead()));
        let ring = (0..capacity as usize * channels).map(|_| AtomicU32::new(0)).collect();
        // The ring grows from the head's end the way it plays: above it
        // forward, below it reversed.
        let (ring_at, wanted) = if way.reversed {
            (head_from, head_end.saturating_sub(1))
        } else {
            (head_end, head_from)
        };
        Window {
            resident: None,
            info: MediaInfo { frames, ..info },
            way: Way { looped, ..way },
            channels,
            head_from,
            head_end,
            head: head.into_boxed_slice(),
            capacity,
            behind,
            ring,
            start: AtomicU64::new(ring_at),
            end: AtomicU64::new(ring_at),
            generation: AtomicU64::new(0),
            wanted: AtomicU64::new(wanted),
            underruns: AtomicU64::new(0),
            offered: AtomicU64::new(u64::MAX),
            offered_distance: AtomicU64::new(u64::MAX),
            offered_frame: AtomicU64::new(0),
            landing: Landing::new(LANDING, channels),
            looping: Landing::new(LANDING, channels),
            outdated: AtomicBool::new(false),
            rest: None,
            file: None,
        }
    }

    /// This window, its landings read from what `file` opens: its frames at
    /// its rate, whatever rate the file is at.
    #[must_use]
    pub fn landing_from(self, file: impl Fn() -> Option<Box<dyn Frames>> + Send + Sync + 'static) -> Window {
        Window {
            file: Some(Box::new(file)),
            ..self
        }
    }

    /// Keep the store's page locks alive for exactly as long as these samples.
    #[must_use]
    pub fn with_resident_samples(mut self, hold: impl FnOnce(&[f32], [&[AtomicU32]; 3]) -> Box<dyn Send + Sync>) -> Self {
        if !self.waits() && self.resident.is_none() {
            self.resident = Some(hold(&self.head, [&self.ring, &self.landing.samples, &self.looping.samples]));
        }
        self
    }

    /// Whether it opens its own file to land from.
    pub fn opens_its_file(&self) -> bool {
        self.file.is_some()
    }

    /// Its file, opened to land from ([`landing_from`](Window::landing_from)).
    pub fn file(&self) -> Option<Box<dyn Frames>> {
        self.file.as_ref()?()
    }

    /// This window, read by a render that waits for its frames rather than
    /// missing them: offline, where a block may take as long as it needs and
    /// must come out the same however fast the disk is. `rest` pauses the
    /// waiting reader a moment (a short sleep, on the side that has one).
    /// It needs no landing ([`Window::land`] only wants the frame), so it
    /// holds none.
    #[must_use]
    pub fn waiting(mut self, rest: fn()) -> Window {
        self.resident = None;
        Window {
            rest: Some(rest),
            landing: Landing::new(0, 1),
            looping: Landing::new(0, 1),
            outdated: AtomicBool::new(false),
            ..self
        }
    }

    /// Its file was written over: what it holds is the recording before.
    pub fn outdate(&self) {
        self.outdated.store(true, Ordering::Relaxed);
    }

    /// Whether its file was written over since it was opened.
    pub fn is_outdated(&self) -> bool {
        self.outdated.load(Ordering::Relaxed)
    }

    /// Whether a read waits for its frames ([`Window::waiting`]).
    pub fn waits(&self) -> bool {
        self.rest.is_some()
    }

    /// [`read`](Window::read); for a [waiting](Window::waiting) window whose
    /// frames aren't here yet, the reader is asked for them (from `from`)
    /// and the read tried again after each rest, at most [`MOST_RESTS`]
    /// times. Playing (no rest), the same as `read`: real-time safe.
    ///
    /// What a waiting window gives is a copy, checked once it's made: the
    /// reader moves the ring on for another clip of the same file while
    /// this one is still read (two clips crossfading), and a render has
    /// nobody to miss a block for, it must come out the same every time.
    pub fn read_waiting(&self, from: u64, until: u64) -> Option<Reading<'_>> {
        let Some(rest) = self.rest else { return self.read(from, until) };
        if let Some(reading) = self.read_copied(from, until) {
            return Some(reading);
        }
        let at = if self.way.reversed { until.saturating_sub(1) } else { from };
        for _ in 0..MOST_RESTS {
            self.want(at);
            rest();
            if let Some(reading) = self.read_copied(from, until) {
                return Some(reading);
            }
        }
        None
    }

    /// [`read`](Window::read), its frames copied out of the window: none if
    /// they weren't all here, or were overwritten while they were copied.
    /// It allocates: only for a [waiting](Window::waiting) window.
    fn read_copied(&self, from: u64, until: u64) -> Option<Reading<'_>> {
        let reading = self.read(from, until)?;
        let until = if self.way.looped { until } else { until.min(self.info.frames) };
        let samples = (from..until)
            .flat_map(|frame| (0..self.channels).map(move |channel| (frame, channel)))
            .map(|(frame, channel)| reading.sample(frame, channel))
            .collect();
        reading.kept().then_some(Reading {
            window: self,
            from,
            until,
            generation: None,
            landing: None,
            copied: Some(samples),
        })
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

    /// Which way it reads.
    pub fn way(&self) -> Way {
        self.way
    }

    /// The player reads from `frame` now (or will next): where the reader
    /// fills from. Real-time safe.
    pub fn want(&self, frame: u64) {
        self.wanted.store(frame, Ordering::Relaxed);
    }

    /// A window shared by several clips (one file, read by every clip of a
    /// track that plays it): each clip offers, once in pass `pass`, how
    /// far it is from the playhead (0 playing, else frames until it
    /// starts) and the frame it would read; the nearest wins, and the
    /// player calls [`Window::publish_offer`] once after all clips have
    /// offered. One player offers into a window. Real-time safe.
    pub fn offer(&self, pass: u64, distance: u64, frame: u64) {
        if self.offered.load(Ordering::Relaxed) != pass {
            self.offered.store(pass, Ordering::Relaxed);
        } else {
            // At a cut the ring starts at the winning offset. A short
            // crossfade starting with the next clip can need earlier
            // samples, before the ring has any history.
            let nearest = self.offered_distance.load(Ordering::Relaxed);
            if distance > nearest || (distance == nearest && frame >= self.offered_frame.load(Ordering::Relaxed)) {
                return;
            }
        }
        self.offered_distance.store(distance, Ordering::Relaxed);
        self.offered_frame.store(frame, Ordering::Relaxed);
    }

    /// Only the winner may move the reader. Acting on a distant clip's
    /// temporary lead would discard the ring under the playing clip.
    pub fn publish_offer(&self, pass: u64) {
        if self.offered.load(Ordering::Relaxed) == pass {
            self.want(self.offered_frame.load(Ordering::Relaxed));
        }
    }

    /// Whether a clip read `apart` frames on from where this window is
    /// wanted (behind it, below 0) is read through it too: its frames are
    /// then in the ring, with as many again past them to play while the
    /// reader comes. A [waiting](Window::waiting) one's reads wait for
    /// theirs, wherever they are.
    pub fn reaches(&self, apart: i64) -> bool {
        let (behind, ahead) = (self.behind / 2, (self.capacity - self.behind) / 2);
        self.waits() || (-(behind as i64)..=ahead as i64).contains(&apart)
    }

    /// Frames `from..until` to read, if all of them are here (frames past
    /// the media's end need nothing: they're silence). Real-time safe.
    /// Check [`Reading::kept`] after reading.
    pub fn read(&self, from: u64, until: u64) -> Option<Reading<'_>> {
        let until = if self.way.looped { until } else { until.min(self.info.frames) };
        // All of it where a locate landed, or the loop starts: from there.
        for landing in [&self.landing, &self.looping] {
            if let Some(generation) = landing.holds(from, until) {
                return Some(Reading {
                    window: self,
                    from,
                    until,
                    generation: None,
                    landing: Some((landing, generation)),
                    copied: None,
                });
            }
        }
        let generation = self.generation.load(Ordering::Acquire);
        let end = self.end.load(Ordering::Acquire);
        let start = self.start.load(Ordering::Relaxed);
        let head = self.head_from..self.head_end;
        // What the head holds at either end of the read is the head's.
        let from = if head.contains(&from) { self.head_end.max(from) } else { from };
        let until = if until > 0 && head.contains(&(until - 1)) && from < self.head_from {
            self.head_from
        } else {
            until
        };
        if from >= until || (head.start <= from && until <= head.end) {
            // All of it in the head, or past the end.
            return Some(Reading {
                window: self,
                from: u64::MAX,
                until: 0,
                generation: None,
                landing: None,
                copied: None,
            });
        }
        (start <= from && until <= end).then_some(Reading {
            window: self,
            from,
            until,
            generation: Some(generation),
            landing: None,
            copied: None,
        })
    }

    /// Count a block this window couldn't play (what it needed wasn't
    /// read yet). Real-time safe.
    pub fn missed(&self) {
        self.underruns.fetch_add(1, Ordering::Relaxed);
    }

    /// Can playback start here without opening a file on the control side?
    pub fn ready_to_land(&self, frame: u64) -> bool {
        let (from, count) = self.lands(frame);
        self.read(from, from.saturating_add(count)).is_some()
    }

    /// Read [`LANDING`] frames from `frame` of `source` (this window's file)
    /// where a locate is about to land, on the control side, before the
    /// locate is made (down to it, for a reversed one, which reads on down):
    /// the first blocks at the new place read them while
    /// the reader starts its ring there. One writer at a time (the control
    /// side); readers see either the old landing or the new, never half.
    pub fn land(&self, source: &mut dyn Frames, frame: u64) {
        if self.waits() {
            // A waiting window has none: its reads wait for the reader.
            self.want(frame);
            return;
        }
        self.read_into(&self.landing, source, frame);
    }

    /// [`land`](Window::land) for where the loop played round starts: kept
    /// beside a locate's, so every pass finds it. A waiting window needs none.
    pub fn land_loop(&self, source: &mut dyn Frames, frame: u64) {
        if !self.waits() {
            self.read_into(&self.looping, source, frame);
        }
    }

    /// Whether the loop's landing starts at `frame`: nothing to read again.
    pub fn loops_from(&self, frame: u64) -> bool {
        let (from, _) = self.lands(frame);
        self.looping.holds(from, from + 1).is_some() && self.looping.from.load(Ordering::Relaxed) == from
    }

    /// The frames of a landing at `frame`, from the lowest, and how many:
    /// on from it, or down to it for a reversed window.
    fn lands(&self, frame: u64) -> (u64, u64) {
        if !self.way.reversed {
            return (frame, LANDING);
        }
        let top = if self.way.looped { u64::MAX } else { self.info.frames };
        let end = frame.saturating_add(1).min(top);
        (end.saturating_sub(LANDING), end.min(LANDING))
    }

    fn read_into(&self, landing: &Landing, source: &mut dyn Frames, frame: u64) {
        // Frames at another rate aren't its frames.
        if source.rate() != self.info.rate {
            return;
        }
        let (frame, count) = self.lands(frame);
        let mut scratch = vec![0.0; count as usize * self.channels];
        // Positions before any wrap, as the window's: a looping window's
        // read round its file.
        let read = read_wrapping(source, frame, &mut scratch, self.channels, self.info.frames, self.way.looped);
        landing.write(frame, &scratch[..read * self.channels], self.channels);
    }

    /// Frames read ahead of where the player wants (0 where the ring isn't
    /// there yet): how urgently the reader should come to it.
    pub fn ahead(&self) -> u64 {
        let wanted = self.wanted.load(Ordering::Relaxed);
        if (self.head_from..self.head_end).contains(&wanted) {
            return self.head_end - wanted + self.end.load(Ordering::Relaxed).saturating_sub(self.head_end);
        }
        let (start, end) = (self.start.load(Ordering::Relaxed), self.end.load(Ordering::Relaxed));
        if wanted < start || wanted > end { 0 } else { end - wanted }
    }

    /// The memory it holds for its frames, bytes (its head, its ring and
    /// its landings).
    pub fn bytes(&self) -> usize {
        let landings = self.landing.samples.len() + self.looping.samples.len();
        self.head.len() * core::mem::size_of::<f32>() + (self.ring.len() + landings) * core::mem::size_of::<AtomicU32>()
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
        if self.way.reversed {
            return self.fill_down(source, scratch, most);
        }
        let frames = if self.way.looped { u64::MAX } else { self.info.frames };
        let wanted = self.wanted.load(Ordering::Relaxed).min(frames);
        let target = if (self.head_from..self.head_end).contains(&wanted) {
            self.head_end
        } else {
            wanted
        };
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
        let read = if self.way.looped {
            read_wrapping(
                source,
                end,
                &mut scratch[..count * self.channels],
                self.channels,
                self.info.frames,
                true,
            )
        } else {
            source.read(end, &mut scratch[..count * self.channels]).min(count)
        };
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

    /// [`Window::fill`] for a reversed window: down from the ring's start
    /// toward where the player wants, keeping `behind` frames above it.
    fn fill_down(&self, source: &mut dyn Frames, scratch: &mut Vec<f32>, most: u64) -> u64 {
        let top = if self.way.looped { u64::MAX } else { self.info.frames };
        let wanted = self.wanted.load(Ordering::Relaxed).min(top.saturating_sub(1));
        // Wanted in the head: fill below it.
        let target = if (self.head_from..self.head_end).contains(&wanted) {
            let Some(below) = self.head_from.checked_sub(1) else { return 0 };
            below
        } else {
            wanted
        };
        let (mut start, mut end) = (self.start.load(Ordering::Relaxed), self.end.load(Ordering::Relaxed));
        if target >= end || target.saturating_add(1) < start {
            // Somewhere the ring isn't: start again just above it.
            let at = target.saturating_add(1).min(top);
            self.start.store(at, Ordering::Relaxed);
            self.end.store(at, Ordering::Relaxed);
            self.generation.fetch_add(1, Ordering::Release);
            (start, end) = (at, at);
        }
        let ahead = self.capacity - self.behind;
        let lowest = target.saturating_add(1).saturating_sub(ahead);
        if start <= lowest {
            return 0;
        }
        let count = (start - lowest).min(most.max(1)) as usize;
        let new_start = start - count as u64;
        // The slots these frames take are the frames a ring above them
        // holds: they go first.
        let kept_end = new_start + self.capacity;
        if end > kept_end {
            end = kept_end;
            self.end.store(end, Ordering::Relaxed);
        }
        fence(Ordering::Release);
        scratch.resize(count * self.channels, 0.0);
        let read = read_wrapping(
            source,
            new_start,
            &mut scratch[..count * self.channels],
            self.channels,
            self.info.frames,
            self.way.looped,
        );
        if read < count {
            return 0;
        }
        for (k, frame) in scratch[..read * self.channels].chunks_exact(self.channels).enumerate() {
            let slot = ((new_start + k as u64) % self.capacity) as usize * self.channels;
            for (into, sample) in self.ring[slot..slot + self.channels].iter().zip(frame) {
                into.store(sample.to_bits(), Ordering::Relaxed);
            }
        }
        self.start.store(new_start, Ordering::Release);
        read as u64
    }
}

/// A read in progress: samples, then whether they held.
pub struct Reading<'a> {
    window: &'a Window,
    /// The frames the ring had to hold, and its generation then: none when
    /// the ring wasn't needed.
    from: u64,
    until: u64,
    generation: Option<u64>,
    /// Read from this landing, at this generation of it.
    landing: Option<(&'a Landing, u64)>,
    /// Frames `from..until` themselves, interleaved, for a render that
    /// waits ([`Window::read_waiting`]): nothing overwrites these.
    copied: Option<Box<[f32]>>,
}

impl Reading<'_> {
    /// Frame `frame`'s sample on `channel` (the last channel past it), one of
    /// the frames asked for.
    pub fn sample(&self, frame: u64, channel: usize) -> f32 {
        if let Some(copied) = &self.copied {
            let channel = channel.min(self.window.channels - 1);
            let at = frame
                .checked_sub(self.from)
                .map(|ahead| ahead as usize * self.window.channels + channel);
            return at.and_then(|at| copied.get(at)).copied().unwrap_or(0.0);
        }
        if let Some((landing, _)) = self.landing {
            let channels = self.window.channels;
            let at = frame.saturating_sub(landing.from.load(Ordering::Relaxed)) as usize * channels + channel.min(channels - 1);
            return landing
                .samples
                .get(at)
                .map_or(0.0, |sample| f32::from_bits(sample.load(Ordering::Relaxed)));
        }
        self.window.sample(frame, channel)
    }

    /// Whether what was read was still there afterwards: nothing in the
    /// ring was overwritten under it, and it wasn't started again.
    pub fn kept(self) -> bool {
        if let Some((landing, generation)) = self.landing {
            fence(Ordering::Acquire);
            return landing.generation.load(Ordering::Relaxed) == generation;
        }
        let Some(generation) = self.generation else { return true };
        fence(Ordering::Acquire);
        let window = self.window;
        window.generation.load(Ordering::Relaxed) == generation
            && window.start.load(Ordering::Relaxed) <= self.from
            && self.until <= window.end.load(Ordering::Relaxed)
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

/// Read `into` full from position `from`: the source's frames, or with
/// `looped` its frames modulo `frames` (from the start again past its
/// end); frames read.
fn read_wrapping(source: &mut dyn Frames, from: u64, into: &mut [f32], channels: usize, frames: u64, looped: bool) -> usize {
    if !looped || frames == 0 {
        return read_all(source, from, into, channels);
    }
    let mut read = 0;
    while read * channels < into.len() {
        let at = (from + read as u64) % frames;
        let room = ((frames - at) as usize).min(into.len() / channels - read);
        let got = read_all(source, at, &mut into[read * channels..(read + room) * channels], channels);
        read += got;
        if got < room {
            break;
        }
    }
    read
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

    const SHAPE: Shape = Shape {
        head: 10,
        ring: 40,
        behind: 10,
    };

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
        assert_eq!(
            window.fill(&mut source, &mut scratch, 1_000),
            40,
            "the whole ring, from the head's end"
        );
        assert!(all_there(&window, 100, 150));
        assert_eq!(
            window.fill(&mut source, &mut scratch, 1_000),
            0,
            "full while the player is at the head"
        );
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

    /// Two crossfading clips of one file share its window, so the reader
    /// moved the ring on for one while a render still read the other: a few
    /// milliseconds of a kit's mics came out different one render in three.
    #[test]
    fn what_a_render_waited_for_stays_as_read_wherever_the_ring_goes() {
        let mut source = Ramp(1_000);
        let window = Window::open(info(1_000), &mut source, 0, SHAPE).waiting(|| {});
        let mut scratch = Vec::new();
        window.fill(&mut source, &mut scratch, 1_000);
        // From the head into the ring.
        let reading = window.read_waiting(5, 30).expect("there");
        window.want(505);
        while window.fill(&mut source, &mut scratch, 1_000) > 0 {}
        for frame in 5..30 {
            assert_eq!(
                (reading.sample(frame, 0), reading.sample(frame, 1)),
                (frame as f32, -(frame as f32))
            );
        }
        assert!(reading.kept());
        // Up to the media's end and past it: silence there.
        window.want(980);
        while window.fill(&mut source, &mut scratch, 1_000) > 0 {}
        let last = window.read_waiting(990, 1_010).expect("there");
        assert_eq!((last.sample(999, 0), last.sample(1_000, 0)), (999.0, 0.0));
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

    #[test]
    fn the_nearest_clip_offering_decides_where_a_shared_window_reads() {
        let mut source = Ramp(1_000);
        let window = Window::open(info(1_000), &mut source, 0, SHAPE);
        let mut scratch = Vec::new();
        window.offer(1, 50, 700);
        window.offer(1, 0, 200);
        window.offer(1, 10, 900);
        window.publish_offer(1);
        window.fill(&mut source, &mut scratch, 1_000);
        assert!(all_there(&window, 200, 230), "the clip playing wins");
        assert!(
            window.read(700, 701).is_none() && window.read(900, 901).is_none(),
            "the others hold nothing"
        );
        // A new pass starts afresh: the nearest of this pass decides.
        window.offer(2, 300, 800);
        window.fill(&mut source, &mut scratch, 1_000);
        assert!(all_there(&window, 200, 230), "an interim offer cannot evict playing audio");
        window.offer(2, 30, 400);
        window.publish_offer(2);
        window.fill(&mut source, &mut scratch, 1_000);
        assert!(all_there(&window, 400, 430));
    }

    #[test]
    fn simultaneous_clips_prefetch_the_start_of_both_in_either_order() {
        for offsets in [[705, 700], [700, 705]] {
            let mut source = Ramp(1_000);
            let window = Window::open(info(1_000), &mut source, 0, SHAPE);
            for frame in offsets {
                window.offer(1, 100, frame);
            }
            window.offer(1, 101, 200);
            window.publish_offer(1);
            window.fill(&mut source, &mut Vec::new(), 1_000);
            assert!(all_there(&window, 700, 720));
            // Two clips already playing have equal distance too.
            window.offer(2, 0, 708);
            window.offer(2, 0, 703);
            window.publish_offer(2);
            assert_eq!(window.wanted.load(Ordering::Relaxed), 703);
        }
    }

    #[test]
    fn what_a_window_reaches_is_in_its_ring_and_a_waiting_one_reaches_anything() {
        let mut source = Ramp(1_000);
        let window = Window::open(info(1_000), &mut source, 0, SHAPE);
        let mut scratch = Vec::new();
        // Played on to 500, the reader keeping up.
        for at in 400..=500 {
            window.want(at);
            while window.fill(&mut source, &mut scratch, 1_000) > 0 {}
        }
        for apart in -60..60 {
            let at = (500 + apart) as u64;
            assert!(!window.reaches(apart) || all_there(&window, at, at + 15), "{apart} frames on");
        }
        assert!(window.reaches(-5) && window.reaches(15), "a slice moved a little");
        assert!(!window.reaches(-60) && !window.reaches(60), "a cut to somewhere else");
        assert!(window.waiting(|| {}).reaches(400));
    }

    #[test]
    fn a_landing_is_there_before_the_ring_gets_there_and_a_new_one_replaces_it() {
        let mut source = Ramp(1_000);
        let window = Window::open(info(1_000), &mut source, 0, SHAPE);
        assert!(window.read(600, 650).is_none(), "far from the head and the ring");
        window.land(&mut source, 600);
        assert!(all_there(&window, 600, 650), "read from the landing, before the reader moves");
        assert!(all_there(&window, 600, 1_000), "to the file's end");
        let landed = window.read(600, 610).expect("there");
        window.land(&mut source, 300);
        assert!(!landed.kept(), "a read across a new landing doesn't hold");
        assert!(all_there(&window, 300, 340));
        // The ring catches up and serves where the landing doesn't reach.
        let mut scratch = Vec::new();
        window.want(300);
        window.fill(&mut source, &mut scratch, 1_000);
        assert!(all_there(&window, 300, 340));
    }

    #[test]
    fn the_loop_s_start_is_there_every_pass_whatever_locates_land() {
        let mut source = Ramp(1_000);
        let window = Window::open(info(1_000), &mut source, 0, SHAPE);
        window.land_loop(&mut source, 300);
        assert!(window.loops_from(300) && !window.loops_from(301));
        let mut scratch = Vec::new();
        for _ in 0..3 {
            assert!(all_there(&window, 300, 340), "back at the loop's start, before the reader moves");
            window.want(900);
            while window.fill(&mut source, &mut scratch, 1_000) > 0 {}
            window.land(&mut source, 600);
            assert!(all_there(&window, 600, 650), "a locate's own landing beside it");
        }
    }

    #[test]
    fn a_reversed_windows_landing_is_read_down_from_where_it_lands() {
        let mut source = Ramp(1_000);
        let way = |looped| Way { reversed: true, looped };
        let window = Window::open_way(info(1_000), &mut source, 999, SHAPE, way(false));
        window.land(&mut source, 600);
        assert!(all_there(&window, 0, 601), "and what plays next is below it");
        assert!(window.read(600, 602).is_none());
        window.land(&mut source, 1_001);
        assert!(all_there(&window, 0, 1_000), "from the file's end, landed past it");
        // Its second time round.
        let window = Window::open_way(info(1_000), &mut source, 2_999, SHAPE, way(true));
        window.land(&mut source, 1_200);
        assert!(wraps_there(&window, 900, 1_201, 1_000));
    }

    /// Whether frames `from..until` read as the ramp's frames modulo
    /// `frames` (a looped window's positions wrap).
    fn wraps_there(window: &Window, from: u64, until: u64, frames: u64) -> bool {
        let Some(reading) = window.read(from, until) else { return false };
        let right = (from..until).all(|f| reading.sample(f, 0) == (f % frames) as f32);
        right && reading.kept()
    }

    #[test]
    fn a_reversed_window_holds_below_its_first_frame_and_fills_down() {
        let mut source = Ramp(1_000);
        let way = Way {
            reversed: true,
            looped: false,
        };
        let window = Window::open_way(info(1_000), &mut source, 500, SHAPE, way);
        assert!(all_there(&window, 491, 501), "the head: its first frame and the nine below");
        assert!(window.read(490, 501).is_none(), "nothing below it yet");
        let mut scratch = Vec::new();
        // The ring's 40, 10 kept above: 30 below the head.
        assert_eq!(window.fill(&mut source, &mut scratch, 1_000), 30);
        assert!(all_there(&window, 461, 501));
        // Played down to 470: 30 below it, its slots taking the top of the
        // ring (481..491 go), 10 kept above it.
        window.want(470);
        assert_eq!(window.fill(&mut source, &mut scratch, 1_000), 20);
        assert!(all_there(&window, 441, 481));
        assert!(window.read(441, 485).is_none(), "481..491 went");
        assert!(all_there(&window, 491, 501), "the head stays");
    }

    #[test]
    fn a_read_the_reversed_reader_overwrites_under_it_isnt_kept() {
        let mut source = Ramp(1_000);
        let window = Window::open_way(
            info(1_000),
            &mut source,
            500,
            SHAPE,
            Way {
                reversed: true,
                looped: false,
            },
        );
        let mut scratch = Vec::new();
        window.fill(&mut source, &mut scratch, 1_000);
        let reading = window.read(481, 491).expect("there");
        window.want(470);
        window.fill(&mut source, &mut scratch, 1_000);
        assert!(!reading.kept(), "its slots were written under it");
    }

    #[test]
    fn a_looped_window_reads_on_past_the_end_from_the_start() {
        // 100 frames, a clip from 90: its head 90..100, then the seam:
        // positions 100.. are frames 0.. again, read before they're needed.
        let mut source = Ramp(100);
        let window = Window::open_way(
            info(100),
            &mut source,
            90,
            SHAPE,
            Way {
                reversed: false,
                looped: true,
            },
        );
        assert!(wraps_there(&window, 90, 100, 100));
        let mut scratch = Vec::new();
        assert_eq!(window.fill(&mut source, &mut scratch, 1_000), 40);
        assert!(wraps_there(&window, 90, 140, 100), "across the seam");
        // Played on to 130 (frame 30): read on to 160, 10 kept behind.
        window.want(130);
        window.fill(&mut source, &mut scratch, 1_000);
        assert!(wraps_there(&window, 120, 160, 100), "on through the next lap");
    }

    #[test]
    fn a_reversed_looped_window_reads_down_across_the_seam() {
        // 100 frames, played down from position 205 (frame 5): 205..196
        // in the head, then down through 199..100 (frames 99..0) and on.
        let mut source = Ramp(100);
        let window = Window::open_way(
            info(100),
            &mut source,
            205,
            SHAPE,
            Way {
                reversed: true,
                looped: true,
            },
        );
        assert!(wraps_there(&window, 196, 206, 100));
        let mut scratch = Vec::new();
        window.fill(&mut source, &mut scratch, 1_000);
        assert!(wraps_there(&window, 166, 206, 100), "down across 200: frames 0 then 99");
    }
}
