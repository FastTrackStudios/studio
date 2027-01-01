//! Does the job of `audio-device` with no sound card: a clock thread of its
//! own calls the engine block after block as time passes, as a sound card
//! would, and plays what it's handed nowhere. What it was handed is kept
//! as numbers anyone can read ([`Heard`]): how many frames, and the
//! loudest sample. So a test (and a machine with no sound card) plays in
//! real time and can tell sound left the engine.
//!
//! The clock thread is the device's real-time thread: it asks the system
//! for real-time scheduling as it starts, as a sound card's audio thread is
//! given (`realtime_thread`; what it got is [`Heard::granted`]), then waits
//! for each block's due time, calls back, and counts with atomics. It
//! allocates nothing once its first block is due (its buffers are made in
//! [`NullDevice::open`]), takes no lock and logs nothing. A block it was
//! woken for more than a block late is an xrun: at normal priority, on a
//! busy machine, a sleep can overrun that.
//!
//! It can also keep what it played ([`NullDevice::with_tape`]): a tape of
//! a fixed length, made when it opens and written with atomics, so a test
//! hears exactly what a real-time play sent out, frame by frame.
//!
//! Each block's time is kept as well ([`BlockTimes`]): how long the
//! engine took, against the block's deadline. The device the engine's
//! performance bench measures with.
//!
//! Only an assembly depends on it.

mod times;

pub use times::{BUCKETS, BlockTimes, Summary, percentile_us};

use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use audio::AudioBuffer;
use audio_device::{AudioDevice, Callback, Config, DeviceError, Status};
use time::Block;

/// What the device was handed, counted as it played.
#[derive(Default)]
struct Counts {
    frames: AtomicU64,
    xruns: AtomicU64,
    late_audio: AtomicU64,
    /// The loudest sample's magnitude, as `f32` bits (for magnitudes, the
    /// bits order as the numbers do).
    loudest: AtomicU32,
    times: BlockTimes,
    work: BlockTimes,
    /// The scheduling the clock thread was given, once it started.
    granted: OnceLock<realtime_thread::Granted>,
    /// What it played, interleaved, as `f32` bits: made at `open`, as long
    /// as [`NullDevice::with_tape`] asked.
    tape: OnceLock<Tape>,
}

struct Tape {
    channels: usize,
    samples: Box<[AtomicU32]>,
}

/// What a null device has played: read from any thread.
#[derive(Clone, Default)]
pub struct Heard {
    counts: Arc<Counts>,
}

impl Counts {
    fn finished(&self, late: bool, previous: f32, peak: f32) {
        if late {
            self.xruns.fetch_add(1, Relaxed);
            if previous.max(peak) > processor::sleep::SILENCE {
                self.late_audio.fetch_add(1, Relaxed);
            }
        }
    }
}

impl Heard {
    /// Late wakes bordering output above the processor sleep floor. Device status retains
    /// every late wake, including silent ones during startup or at rest.
    pub fn late_audio(&self) -> u64 {
        self.counts.late_audio.load(Relaxed)
    }

    /// Frames it has asked the engine for: its clock.
    /// The scheduling the clock thread was given (none before it started):
    /// real-time where the system allows it, else normal and why.
    pub fn granted(&self) -> Option<realtime_thread::Granted> {
        self.counts.granted.get().cloned()
    }

    pub fn frames(&self) -> u64 {
        self.counts.frames.load(Relaxed)
    }

    /// The loudest sample it was handed, on any channel, since it opened.
    pub fn loudest(&self) -> f32 {
        f32::from_bits(self.counts.loudest.load(Relaxed))
    }

    /// How long each block took the engine, against its deadline.
    pub fn times(&self) -> &BlockTimes {
        &self.counts.times
    }

    /// The processor time each block took the clock thread (its whole time
    /// where the system doesn't say): what the engine did there, without
    /// what the thread was off its core for. Nor is what the engine waited
    /// for in it, or what its workers did.
    pub fn work(&self) -> &BlockTimes {
        &self.counts.work
    }

    /// What it played from its first frame, interleaved, and its channels:
    /// as far as it has played and its tape is long. `None`: it has no
    /// tape ([`NullDevice::with_tape`]) or hasn't opened.
    pub fn tape(&self) -> Option<(usize, Vec<f32>)> {
        let tape = self.counts.tape.get()?;
        let played = usize::try_from(self.frames()).unwrap_or(usize::MAX).saturating_mul(tape.channels);
        let samples = tape
            .samples
            .iter()
            .take(played)
            .map(|bits| f32::from_bits(bits.load(Relaxed)))
            .collect();
        Some((tape.channels, samples))
    }
}

/// An output that plays nowhere, in real time.
#[derive(Default)]
pub struct NullDevice {
    heard: Heard,
    config: Option<Config>,
    stopping: Arc<AtomicBool>,
    clock: Option<JoinHandle<()>>,
    starting: Option<fn()>,
    tape_frames: usize,
}

impl NullDevice {
    pub fn new() -> Self {
        Self::default()
    }

    /// One whose clock thread calls `start` once, before its first block:
    /// a test marks the thread with it, to watch what the thread does.
    pub fn starting_with(start: fn()) -> Self {
        let mut device = Self::default();
        device.starting = Some(start);
        device
    }

    /// One that keeps its first `frames` frames ([`Heard::tape`]).
    pub fn with_tape(mut self, frames: usize) -> Self {
        self.tape_frames = frames;
        self
    }

    /// What it has played, to read while it plays.
    pub fn heard(&self) -> Heard {
        self.heard.clone()
    }

    /// Stop its clock: no block is called back after this returns.
    pub fn stop(&mut self) {
        self.stopping.store(true, Relaxed);
        if let Some(clock) = self.clock.take() {
            let _ = clock.join();
        }
    }
}

impl Drop for NullDevice {
    fn drop(&mut self) {
        self.stop();
    }
}

impl AudioDevice for NullDevice {
    fn name(&self) -> String {
        "null".into()
    }

    fn open(&mut self, config: Config, mut callback: Box<dyn Callback>) -> Result<(), DeviceError> {
        if self.config.is_some() {
            return Err(DeviceError::AlreadyOpen);
        }
        if config.block_frames == 0 || config.rate.hz() == 0 {
            return Err(DeviceError::Unsupported {
                hz: config.rate.hz(),
                channels: config.channels,
            });
        }
        // Its inputs hear nothing: silence, made once.
        let input = AudioBuffer::new(config.inputs, config.block_frames);
        let mut out = AudioBuffer::new(config.channels, config.block_frames);
        if self.tape_frames > 0 {
            let channels = config.channels as usize;
            let samples = (0..self.tape_frames * channels).map(|_| AtomicU32::new(0)).collect();
            // Opened once (`AlreadyOpen` above): the tape is unset here.
            let _ = self.heard.counts.tape.set(Tape { channels, samples });
        }
        let (counts, stopping, starting) = (self.heard.counts.clone(), self.stopping.clone(), self.starting);
        let hz = u128::from(config.rate.hz());
        let block = Duration::from_nanos(u64::try_from(u128::from(config.block_frames) * 1_000_000_000 / hz).unwrap_or(u64::MAX));
        let clock = thread::Builder::new()
            .name("null device".into())
            .spawn(move || {
                // Real-time for blocks of this length, as a sound card's
                // thread is; kept for as long as the clock runs. Before the
                // start hook: asking may allocate (the reason it was
                // refused, on Linux without the right), and a test watching
                // the audio thread for allocations starts watching there.
                let promoted = realtime_thread::promote_current(realtime_thread::Role::Audio, block, None);
                let _ = counts.granted.set(promoted.granted.clone());
                if let Some(start) = starting {
                    start();
                }
                let started = Instant::now();
                let mut frames = 0u64;
                let mut previous = 0.;
                while !stopping.load(Relaxed) {
                    let due = started + Duration::from_nanos(u64::try_from(u128::from(frames) * 1_000_000_000 / hz).unwrap_or(u64::MAX));
                    let now = Instant::now();
                    if due > now {
                        thread::sleep(due - now);
                    }
                    let woke = Instant::now();
                    let late = woke.saturating_duration_since(due);

                    let late_ns = u64::try_from(late.as_nanos()).unwrap_or(u64::MAX);
                    let worked = realtime_thread::cpu_time();
                    callback.block(&Block::new(frames, config.block_frames, config.rate), late_ns, &input, &mut out);
                    let took = u64::try_from(woke.elapsed().as_nanos()).unwrap_or(u64::MAX);
                    let work = realtime_thread::cpu_time().zip(worked).map_or(took, |(after, before)| {
                        u64::try_from(after.saturating_sub(before).as_nanos()).unwrap_or(u64::MAX)
                    });
                    let block_ns = u64::try_from(block.as_nanos()).unwrap_or(u64::MAX);
                    counts.times.record(late_ns, took, block_ns);
                    counts.work.record(0, work, block_ns);
                    if let Some(tape) = counts.tape.get() {
                        let first = usize::try_from(frames).unwrap_or(usize::MAX);
                        for channel in 0..out.channels().min(tape.channels) {
                            for (n, sample) in out.channel(channel).iter().take(config.block_frames as usize).enumerate() {
                                if let Some(slot) = first
                                    .checked_add(n)
                                    .and_then(|f| f.checked_mul(tape.channels))
                                    .and_then(|i| tape.samples.get(i + channel))
                                {
                                    slot.store(sample.to_bits(), Relaxed);
                                }
                            }
                        }
                    }
                    let mut loudest = 0.0f32;
                    for channel in 0..out.channels() {
                        for sample in out.channel(channel).iter().take(config.block_frames as usize) {
                            loudest = loudest.max(sample.abs());
                        }
                    }
                    counts.finished(late > block, previous, loudest);
                    previous = loudest;
                    if loudest.is_finite() {
                        counts.loudest.fetch_max(loudest.to_bits(), Relaxed);
                    }
                    frames += u64::from(config.block_frames);
                    counts.frames.store(frames, Relaxed);
                }
            })
            .map_err(|why| DeviceError::Driver(format!("the null device's clock didn't start: {why}")))?;
        self.config = Some(config);
        self.clock = Some(clock);
        Ok(())
    }

    fn status(&self) -> Status {
        Status {
            config: self.config,
            frames: self.heard.frames(),
            xruns: self.heard.counts.xruns.load(Relaxed),
            ..Status::default()
        }
    }
}

#[cfg(test)]
mod tests;
