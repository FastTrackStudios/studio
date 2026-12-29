//! The memory a sandboxed plug-in's blocks cross in: one file both
//! processes map, read and written only as `AtomicU32` words, so neither
//! side needs a lock and neither can see a torn handshake.
//!
//! The handshake is two counters. The engine writes a block (its audio,
//! notes, automation and the runs of its timeline), then stores the block's number in
//! `posted` (release). The child sees it (acquire), runs the block, writes
//! the sound out, then stores the same number in `done` (release). A block
//! is the child's from `posted` until `done`; the engine touches nothing
//! but `posted` meanwhile, so a late child never reads a half-written one.
//!
//! A child idle a while sleeps on `posted` ([`Region::sleep_until_posted`])
//! with `sleeping` set; posting wakes it then, and only then
//! ([`crate::wake`]): a busy child never costs the engine a system call.

use std::{
    fs::{File, OpenOptions},
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

use memmap2::MmapMut;
use midi::MidiEvent;
use transport::TimelineEvent;

/// The most notes one block carries; more are dropped.
pub const NOTES: usize = 256;
/// The most automation values one block carries; more are dropped.
pub const VALUES: usize = 256;
/// The most runs of the timeline one block carries: a block is split at
/// every locate and loop wrap, so it rarely holds more than one.
pub const RUNS: usize = 16;

/// The words one run of the timeline takes.
const RUN: usize = 19;

/// "FTS" and the layout's own letter: a file that is a block region.
const MAGIC: u32 = 0x4654_5343;

/// Each field's first word.
mod word {
    pub const MAGIC: usize = 0;
    pub const POSTED: usize = 1;
    pub const DONE: usize = 2;
    pub const CHANNELS: usize = 3;
    pub const MAX_FRAMES: usize = 4;
    pub const FRAMES: usize = 5;
    pub const RATE: usize = 6;
    /// The engine's clock at the block's first frame (two words).
    pub const START: usize = 7;
    /// The latency the engine's graph compensates the plug-in for
    /// (`u32::MAX`: not said yet).
    pub const GRANTED: usize = 9;
    pub const RUN_COUNT: usize = 10;
    /// Whether the child sleeps on `POSTED` (1) or watches it (0).
    pub const SLEEPING: usize = 11;
    /// Whether the engine sleeps on `DONE` (1) or watches it (0).
    pub const WAITING: usize = 12;
    /// Whether the block is played live (1), due within its own length.
    pub const LIVE: usize = 13;
    /// Each run of the timeline ([`RUN`](super::RUN) words): its offset,
    /// position (two words), playing, tempo (two), metronome, rate (two),
    /// fraction (two), meter (numerator and denominator, a half each),
    /// whether it's looping, the loop's start and end (two each).
    pub const RUNS: usize = 14;
    pub const NOTE_COUNT: usize = RUNS + super::RUN * super::RUNS;
    /// Each note: its frame, then its three bytes.
    pub const NOTES: usize = NOTE_COUNT + 1;
    pub const VALUE_COUNT: usize = NOTES + 2 * super::NOTES;
    /// Each value: its clock position (two words), its index, its value
    /// (an `f64`, two words).
    pub const VALUES: usize = VALUE_COUNT + 1;
    pub const AUDIO: usize = VALUES + 5 * super::VALUES;
}

/// How big a region is: the graph's channels on each port (the sound in,
/// the sound out, the key in), and its longest block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub channels: u16,
    pub max_frames: u32,
}

impl Shape {
    fn words(self) -> usize {
        word::AUDIO + LANES * usize::from(self.channels) * self.max_frames as usize
    }
}

/// The region's sound: the graph's sound in, the plug-in's out, and the
/// graph's key in (a sidechain's), in that order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    In,
    Out,
    Key,
}

const LANES: usize = 3;

/// What a block carries besides its sound.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Header {
    pub frames: u32,
    pub rate: u32,
    pub start: u64,
    /// Played live: the engine needs it back within the block's own length.
    /// One rendered offline takes as long as it takes.
    pub live: bool,
}

/// One automation value: on clock position `at`, parameter `index` to
/// `value` (normalized).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Value {
    pub at: u64,
    pub index: u32,
    pub value: f64,
}

/// A mapped region. The engine [`create`](Region::create)s it (and removes
/// its file when dropped); the child [`open`](Region::open)s it.
pub struct Region {
    map: MmapMut,
    shape: Shape,
    path: PathBuf,
    owner: bool,
}

impl Region {
    /// A new region at `path`, sized for `shape`, every word zero.
    ///
    /// # Errors
    ///
    /// The file couldn't be made or mapped.
    pub fn create(path: &Path, shape: Shape) -> io::Result<Region> {
        let file = OpenOptions::new().read(true).write(true).create_new(true).open(path)?;
        file.set_len((shape.words() * 4) as u64)?;
        let region = Region {
            map: map(&file)?,
            shape,
            path: path.to_path_buf(),
            owner: true,
        };
        region.store(word::CHANNELS, u32::from(shape.channels));
        region.store(word::MAX_FRAMES, shape.max_frames);
        region.store(word::GRANTED, u32::MAX);
        region.words()[word::MAGIC].store(MAGIC, Ordering::Release);
        Ok(region)
    }

    /// The region the engine made at `path`.
    ///
    /// # Errors
    ///
    /// The file couldn't be opened or mapped, or isn't a region.
    pub fn open(path: &Path) -> io::Result<Region> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        let len = file.metadata()?.len() as usize;
        if len < word::AUDIO * 4 {
            return Err(io::Error::other("too small to be a block region"));
        }
        let mut region = Region {
            map: map(&file)?,
            shape: Shape {
                channels: 0,
                max_frames: 0,
            },
            path: path.to_path_buf(),
            owner: false,
        };
        if region.words()[word::MAGIC].load(Ordering::Acquire) != MAGIC {
            return Err(io::Error::other("not a block region"));
        }
        region.shape = Shape {
            channels: region.load(word::CHANNELS) as u16,
            max_frames: region.load(word::MAX_FRAMES),
        };
        if region.shape.words() * 4 > len {
            return Err(io::Error::other("a block region shorter than its shape"));
        }
        Ok(region)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn shape(&self) -> Shape {
        self.shape
    }

    fn words(&self) -> &[AtomicU32] {
        let words = self.map.len() / 4;
        // SAFETY: the mapping is page-aligned, so 4-aligned, and `words`
        // whole words long. `AtomicU32` has `u32`'s size and alignment and
        // every bit pattern is a valid one. Shared mutation through `&` is
        // what atomics are for, and every access here (and in the other
        // process, which maps the same file) is atomic. The slice borrows
        // `self`, so it can't outlive the mapping.
        unsafe { std::slice::from_raw_parts(self.map.as_ptr().cast::<AtomicU32>(), words) }
    }

    fn load(&self, at: usize) -> u32 {
        self.words()[at].load(Ordering::Relaxed)
    }

    fn store(&self, at: usize, value: u32) {
        self.words()[at].store(value, Ordering::Relaxed);
    }

    fn load_u64(&self, at: usize) -> u64 {
        u64::from(self.load(at)) | (u64::from(self.load(at + 1)) << 32)
    }

    fn store_u64(&self, at: usize, value: u64) {
        self.store(at, value as u32);
        self.store(at + 1, (value >> 32) as u32);
    }

    /// The last block the engine posted.
    pub fn posted(&self) -> u32 {
        self.words()[word::POSTED].load(Ordering::Acquire)
    }

    /// Hand block `number` to the child: everything written before this is
    /// seen by the child once it sees `number`. A child asleep on `posted`
    /// is woken (one system call, which never blocks); one awake isn't.
    pub fn post(&self, number: u32) {
        let words = self.words();
        // Sequentially consistent with the child's `sleeping` then `posted`:
        // either it sees this block before it sleeps, or this sees it asleep.
        words[word::POSTED].store(number, Ordering::SeqCst);
        if words[word::SLEEPING].load(Ordering::SeqCst) != 0 {
            crate::wake::wake(&words[word::POSTED]);
        }
    }

    /// The child: sleep until a block after `seen` is posted, or `timeout`
    /// passes (to look at whether it should stop).
    pub fn sleep_until_posted(&self, seen: u32, timeout: std::time::Duration) {
        let words = self.words();
        words[word::SLEEPING].store(1, Ordering::SeqCst);
        if words[word::POSTED].load(Ordering::SeqCst) == seen {
            crate::wake::sleep_while(&words[word::POSTED], seen, timeout);
        }
        words[word::SLEEPING].store(0, Ordering::SeqCst);
    }

    /// The last block the child finished.
    pub fn done(&self) -> u32 {
        self.words()[word::DONE].load(Ordering::Acquire)
    }

    /// The graph compensates the plug-in `frames` from the next block on.
    pub fn grant(&self, frames: u32) {
        self.words()[word::GRANTED].store(frames.min(u32::MAX - 1), Ordering::Release);
    }

    /// What the graph compensates the plug-in for, once it has said.
    pub fn granted(&self) -> Option<u32> {
        Some(self.words()[word::GRANTED].load(Ordering::Acquire)).filter(|frames| *frames != u32::MAX)
    }

    /// Hand block `number`'s sound back. An engine asleep on `done` is
    /// woken (one system call, which never blocks); one watching isn't.
    pub fn finish(&self, number: u32) {
        let words = self.words();
        // Sequentially consistent with the engine's `waiting` then `done`:
        // either it sees this block before it sleeps, or this sees it asleep.
        words[word::DONE].store(number, Ordering::SeqCst);
        if words[word::WAITING].load(Ordering::SeqCst) != 0 {
            crate::wake::wake(&words[word::DONE]);
        }
    }

    /// The engine: sleep while the child's last finished block is still
    /// `seen`, up to `timeout`. May return early (a wake, a signal, the
    /// block already done): the caller looks again.
    pub fn sleep_while_done_is(&self, seen: u32, timeout: std::time::Duration) {
        let words = self.words();
        words[word::WAITING].store(1, Ordering::SeqCst);
        if words[word::DONE].load(Ordering::SeqCst) == seen {
            crate::wake::sleep_while(&words[word::DONE], seen, timeout);
        }
        words[word::WAITING].store(0, Ordering::SeqCst);
    }

    pub fn write_header(&self, header: &Header) {
        self.store(word::FRAMES, header.frames.min(self.shape.max_frames));
        self.store(word::RATE, header.rate);
        self.store_u64(word::START, header.start);
        self.store(word::LIVE, u32::from(header.live));
    }

    pub fn header(&self) -> Header {
        Header {
            frames: self.load(word::FRAMES).min(self.shape.max_frames),
            rate: self.load(word::RATE),
            start: self.load_u64(word::START),
            live: self.load(word::LIVE) != 0,
        }
    }

    /// Run `n` of the block's timeline (0 is the first), as the event that
    /// starts it; runs past [`RUNS`] are dropped. Then [`set_runs`](Self::set_runs).
    pub fn write_run(&self, n: usize, run: &TimelineEvent) {
        if n >= RUNS {
            return;
        }
        let at = word::RUNS + RUN * n;
        self.store(at, run.offset);
        self.store_u64(at + 1, run.position.0 as u64);
        self.store(at + 3, u32::from(run.playing));
        self.store_u64(at + 4, run.bpm.to_bits());
        self.store(at + 6, u32::from(run.metronome));
        self.store_u64(at + 7, run.rate.to_bits());
        self.store_u64(at + 9, run.fraction.to_bits());
        self.store(at + 11, (u32::from(run.meter.numerator) << 16) | u32::from(run.meter.denominator));
        self.store(at + 12, u32::from(run.looping.is_some()));
        let range = run.looping.unwrap_or(transport::LoopRange {
            start: time::Samples(0),
            end: time::Samples(0),
        });
        self.store_u64(at + 13, range.start.0 as u64);
        self.store_u64(at + 15, range.end.0 as u64);
        self.store_u64(at + 17, run.quarters_past.to_bits());
    }

    /// How many runs the block's timeline has.
    pub fn set_runs(&self, count: usize) {
        self.store(word::RUN_COUNT, count.min(RUNS) as u32);
    }

    /// The block's timeline, one event per run, in order.
    pub fn runs(&self) -> impl Iterator<Item = TimelineEvent> + '_ {
        let count = (self.load(word::RUN_COUNT) as usize).min(RUNS);
        (0..count).map(|n| {
            let at = word::RUNS + RUN * n;
            let meter = self.load(at + 11);
            let looping = (self.load(at + 12) != 0).then(|| transport::LoopRange {
                start: time::Samples(self.load_u64(at + 13) as i64),
                end: time::Samples(self.load_u64(at + 15) as i64),
            });
            TimelineEvent {
                offset: self.load(at),
                position: time::Samples(self.load_u64(at + 1) as i64),
                playing: self.load(at + 3) != 0,
                bpm: f64::from_bits(self.load_u64(at + 4)),
                quarters_past: f64::from_bits(self.load_u64(at + 17)),
                metronome: self.load(at + 6) != 0,
                rate: f64::from_bits(self.load_u64(at + 7)),
                fraction: f64::from_bits(self.load_u64(at + 9)),
                meter: transport::Meter {
                    numerator: (meter >> 16) as u16,
                    denominator: meter as u16,
                },
                looping,
            }
        })
    }

    /// The block's notes, at most [`NOTES`], each with whether it's live
    /// (the fourth byte of its word); how many were written.
    pub fn write_notes<'a>(&self, notes: impl IntoIterator<Item = (&'a MidiEvent, bool)>) -> usize {
        let mut count = 0;
        for (note, live) in notes.into_iter().take(NOTES) {
            let [status, key, velocity] = note.bytes;
            let at = word::NOTES + 2 * count;
            self.store(at, note.offset);
            self.store(at + 1, u32::from_le_bytes([status, key, velocity, u8::from(live)]));
            count += 1;
        }
        self.store(word::NOTE_COUNT, count as u32);
        count
    }

    /// The block's notes, each with whether it's live.
    pub fn notes(&self) -> impl Iterator<Item = (MidiEvent, bool)> + '_ {
        let count = (self.load(word::NOTE_COUNT) as usize).min(NOTES);
        (0..count).map(|n| {
            let at = word::NOTES + 2 * n;
            let [status, key, velocity, live] = self.load(at + 1).to_le_bytes();
            let note = MidiEvent {
                offset: self.load(at),
                bytes: [status, key, velocity],
                turn: None,
            };
            (note, live != 0)
        })
    }

    /// The block's automation, at most [`VALUES`]; how many were written.
    pub fn write_values(&self, values: &[Value]) -> usize {
        let values = &values[..values.len().min(VALUES)];
        for (n, value) in values.iter().enumerate() {
            let at = word::VALUES + 5 * n;
            self.store_u64(at, value.at);
            self.store(at + 2, value.index);
            self.store_u64(at + 3, value.value.to_bits());
        }
        self.store(word::VALUE_COUNT, values.len() as u32);
        values.len()
    }

    pub fn values(&self) -> impl Iterator<Item = Value> + '_ {
        let count = (self.load(word::VALUE_COUNT) as usize).min(VALUES);
        (0..count).map(|n| {
            let at = word::VALUES + 5 * n;
            Value {
                at: self.load_u64(at),
                index: self.load(at + 2),
                value: f64::from_bits(self.load_u64(at + 3)),
            }
        })
    }

    fn channel(&self, lane: Lane, channel: usize) -> &[AtomicU32] {
        let frames = self.shape.max_frames as usize;
        let channels = usize::from(self.shape.channels);
        let first = word::AUDIO + (lane as usize * channels + channel.min(channels.saturating_sub(1))) * frames;
        &self.words()[first..first + frames]
    }

    /// Write `samples` into channel `channel` of `lane`.
    pub fn write_channel(&self, lane: Lane, channel: usize, samples: &[f32]) {
        for (word, sample) in self.channel(lane, channel).iter().zip(samples) {
            word.store(sample.to_bits(), Ordering::Relaxed);
        }
    }

    /// Silence the first `frames` of channel `channel` of `lane`.
    pub fn silence_channel(&self, lane: Lane, channel: usize, frames: usize) {
        for word in self.channel(lane, channel).iter().take(frames) {
            word.store(0, Ordering::Relaxed);
        }
    }

    /// Read channel `channel` of `lane` into `samples`.
    pub fn read_channel(&self, lane: Lane, channel: usize, samples: &mut [f32]) {
        for (sample, word) in samples.iter_mut().zip(self.channel(lane, channel)) {
            *sample = f32::from_bits(word.load(Ordering::Relaxed));
        }
    }
}

/// Whether `file` holds a region, of this layout or an older one.
pub(crate) fn is_one(file: &mut File) -> bool {
    let mut first = [0; 4];
    file.read_exact(&mut first).is_ok() && u32::from_ne_bytes(first) >> 8 == MAGIC >> 8
}

fn map(file: &File) -> io::Result<MmapMut> {
    // SAFETY: the file is ours (made for this region) and the child's; both
    // touch the mapping only through `AtomicU32`s (`Region::words`), so the
    // other process writing it is never a data race, and nothing truncates
    // it while it's mapped.
    unsafe { MmapMut::map_mut(file) }
}

impl Drop for Region {
    fn drop(&mut self) {
        if self.owner {
            // Ignored: a child that still maps it keeps its pages until it
            // exits, and one left behind is the next engine's to remove
            // (`crate::leftovers`).
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("plugin-sandbox-test-{}-{name}", std::process::id()))
    }

    fn run(offset: u32, position: i64, playing: bool) -> TimelineEvent {
        TimelineEvent {
            offset,
            position: time::Samples(position),
            playing,
            bpm: 133.25,
            quarters_past: -2.5,
            metronome: true,
            rate: 1.0,
            fraction: 0.5,
            // 7/8, looping round 1 000 to 9 000.
            meter: transport::Meter {
                numerator: 7,
                denominator: 8,
            },
            looping: Some(transport::LoopRange {
                start: time::Samples(1_000),
                end: time::Samples(9_000),
            }),
        }
    }

    #[test]
    fn a_child_asleep_on_posted_is_woken_by_the_post() {
        let made = Region::create(
            &path("wake"),
            Shape {
                channels: 1,
                max_frames: 4,
            },
        )
        .unwrap();
        let opened = Region::open(made.path()).unwrap();
        let child = std::thread::spawn(move || {
            let started = std::time::Instant::now();
            while opened.posted() == 0 {
                opened.sleep_until_posted(0, std::time::Duration::from_secs(10));
            }
            (started.elapsed(), opened.posted())
        });
        made.post(1);
        let (slept, posted) = child.join().unwrap();
        assert_eq!(posted, 1);
        assert!(slept < std::time::Duration::from_secs(5), "woken, not timed out: {slept:?}");
    }

    #[test]
    fn an_engine_asleep_on_done_is_woken_by_the_finish() {
        let made = Region::create(
            &path("done-wake"),
            Shape {
                channels: 1,
                max_frames: 4,
            },
        )
        .unwrap();
        let opened = Region::open(made.path()).unwrap();
        let engine = std::thread::spawn(move || {
            let started = std::time::Instant::now();
            while made.done() == 0 {
                made.sleep_while_done_is(0, std::time::Duration::from_secs(10));
            }
            (started.elapsed(), made.done())
        });
        opened.finish(1);
        let (slept, done) = engine.join().unwrap();
        assert_eq!(done, 1);
        assert!(slept < std::time::Duration::from_secs(5), "woken, not timed out: {slept:?}");
    }

    /// The thread's own CPU time so far.
    fn thread_cpu() -> std::time::Duration {
        let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: writes the one timespec it's given.
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut now) };
        std::time::Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
    }

    #[test]
    fn an_engine_waiting_on_a_slow_child_holds_no_core() {
        let made = Region::create(
            &path("done-idle"),
            Shape {
                channels: 1,
                max_frames: 4,
            },
        )
        .unwrap();
        let opened = Region::open(made.path()).unwrap();
        let engine = std::thread::spawn(move || {
            let before = thread_cpu();
            while made.done() == 0 {
                made.sleep_while_done_is(0, std::time::Duration::from_secs(10));
            }
            thread_cpu() - before
        });
        std::thread::sleep(std::time::Duration::from_millis(100));
        opened.finish(1);
        let used = engine.join().unwrap();
        assert!(used < std::time::Duration::from_millis(20), "a 100 ms wait used {used:?} of a core");
    }

    #[test]
    fn what_one_side_writes_the_other_reads() {
        let made = Region::create(
            &path("roundtrip"),
            Shape {
                channels: 2,
                max_frames: 8,
            },
        )
        .unwrap();
        let opened = Region::open(made.path()).unwrap();
        assert_eq!(opened.shape(), made.shape());
        let header = Header {
            frames: 8,
            rate: 48_000,
            start: 1 << 40,
            live: true,
        };
        made.write_header(&header);
        made.write_notes([
            (&MidiEvent::note_on(3, 1, 60, 100), false),
            (&MidiEvent::note_on(9, 0, 64, 90), true),
        ]);
        // A loop wrap on frame 5: two runs.
        let wrap = [run(0, 9_000, true), run(5, 1_000, true)];
        wrap.iter().enumerate().for_each(|(n, event)| made.write_run(n, event));
        made.set_runs(wrap.len());
        made.write_values(&[Value {
            at: 7,
            index: 2,
            value: 0.25,
        }]);
        made.write_channel(Lane::In, 1, &[0.5; 8]);
        made.post(1);
        assert_eq!(opened.posted(), 1);
        assert_eq!(opened.header(), header);
        assert_eq!(
            opened.notes().collect::<Vec<_>>(),
            [(MidiEvent::note_on(3, 1, 60, 100), false), (MidiEvent::note_on(9, 0, 64, 90), true)],
            "each note keeps whether it's live"
        );
        assert_eq!(opened.runs().collect::<Vec<_>>(), wrap);
        assert_eq!(
            opened.values().collect::<Vec<_>>(),
            [Value {
                at: 7,
                index: 2,
                value: 0.25
            }]
        );
        let mut read = [0.0; 8];
        opened.read_channel(Lane::In, 1, &mut read);
        assert_eq!(read, [0.5; 8]);
        opened.write_channel(Lane::Out, 0, &[-1.0; 8]);
        opened.finish(1);
        assert_eq!(made.done(), 1);
        made.read_channel(Lane::Out, 0, &mut read);
        assert_eq!(read, [-1.0; 8]);
        made.write_channel(Lane::Key, 1, &[0.25; 8]);
        opened.read_channel(Lane::Key, 1, &mut read);
        assert_eq!(read, [0.25; 8], "the key is a lane of its own");
        opened.read_channel(Lane::In, 1, &mut read);
        assert_eq!(read, [0.5; 8]);
    }

    #[test]
    fn the_engine_s_region_goes_with_it_and_a_stranger_file_is_refused() {
        let path = path("owned");
        let made = Region::create(
            &path,
            Shape {
                channels: 1,
                max_frames: 4,
            },
        )
        .unwrap();
        drop(made);
        assert!(!path.exists());
        std::fs::write(&path, vec![0u8; 8192]).unwrap();
        assert!(Region::open(&path).is_err(), "no magic, no region");
        std::fs::remove_file(&path).unwrap();
    }
}
