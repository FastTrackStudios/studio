//! A sandboxed plug-in's sound, as the engine's graph holds it: each block
//! is written to the [`Region`] and handed to the child, and the audio
//! thread waits until the child is done or a fixed deadline passes: it
//! spins for [`SPIN`], then sleeps on the region until the child's finish
//! wakes it, so a slow block holds no core the child could use.
//!
//! - **Late:** the block passes its sound dry, and the child gets no new
//!   block until it has finished the one it has (its late sound is thrown
//!   away). Every late block is counted ([`Watch::late`]).
//! - **Dead** (the host saw the child exit, [`Watch::die`]): every block
//!   passes dry at once, with no waiting.
//! - **Dry is late by the latency the graph compensates**: a block passed
//!   dry lines up with every path compensated around the slot.
//! - **Latency.** What the graph compensates ([`Processor::compensate`])
//!   goes to the child's processor before its next block: a plug-in that
//!   restarted with another latency plays it from the block the graph
//!   grants it.
//!
//! `process` allocates nothing and takes no lock: it spins on the region's
//! counters and reads the monotonic clock (a vDSO read on Linux,
//! `mach_absolute_time` on macOS) every few spins. Its system calls are the
//! wake a post makes when the child sleeps waiting for a block (a futex or
//! `__ulock` wake, which never blocks) and, past [`SPIN`], its own sleep on
//! the region until the child is done (a futex or `__ulock` wait, bounded by
//! the deadline).

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use audio::Audio;
use midi::Midi;
use processor::{Direction, Inputs, Outputs, Port, Processor};
use time::Block;
use transport::{Follow, Timeline, TimelineEvent};

use crate::region::{Header, Lane, Region, VALUES, Value};

/// How long a block spins for its child before it sleeps: a plug-in that
/// answers this fast costs no system call, and one that doesn't leaves the
/// core to the child. (Spinning for the whole wait, every graph worker on a
/// sandboxed slot held a core its child needed: the Coco mix's whole-song
/// render took 1,131 s, the engine 6,219 s of CPU; sleeping, 471 s and 1,311 s.)
pub const SPIN: Duration = Duration::from_micros(20);

/// What the audio thread and the host share about one sandboxed instance.
#[derive(Debug, Default)]
pub struct Watch {
    pub(crate) first_dry: Arc<AtomicU64>,
    dead: AtomicBool,
    late: AtomicU64,
    dropped: AtomicU64,
}

impl Watch {
    /// The child has gone: every block passes dry from now on.
    pub fn die(&self) {
        self.dead.store(true, Ordering::Release);
    }

    pub fn is_dead(&self) -> bool {
        self.dead.load(Ordering::Acquire)
    }

    /// Blocks that passed dry because the child was late with one.
    pub fn late(&self) -> u64 {
        self.late.load(Ordering::Relaxed)
    }

    /// Automation values dropped because a block had no room for them.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

/// Which graph input is which, by the ports' names.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Wiring {
    pub sound: Option<usize>,
    pub key: Option<usize>,
    pub notes: Option<usize>,
    /// Live notes, on a plug-in that tells them from the track's.
    pub live: Option<usize>,
    pub timeline: Option<usize>,
}

/// The ports a main's pairs are on, in order: `first` (`in` or `out`),
/// then `main2`, `main3`, … as far as it has them. Channel `c` of the main
/// is side `c % 2` of the pair `c / 2`, and is channel `c` of its lane in
/// the region.
pub(crate) fn main_pairs(ports: &[Port], direction: Direction, first: &str) -> Vec<usize> {
    let at = |name: &str| {
        ports
            .iter()
            .filter(|port| port.direction == direction)
            .position(|port| port.name == name)
    };
    let Some(head) = at(first) else { return Vec::new() };
    std::iter::once(head)
        .chain(plugin_audio::MAIN_PAIRS.iter().map_while(|name| at(name)))
        .collect()
}

/// Channel `c` of the main whose pairs are on `pairs` (a mono pair's one
/// channel on both its sides), if it's there.
fn main_channel<'a>(inputs: &'a Inputs<'_>, pairs: &[usize], c: usize) -> Option<&'a [f32]> {
    let buffer = inputs.get::<Audio>(*pairs.get(c / 2)?)?;
    let channels = buffer.channels();
    (channels > 0).then(|| buffer.channel((c % 2).min(channels - 1)))
}

impl Wiring {
    pub(crate) fn of(ports: &[Port]) -> Wiring {
        let input = |name: &str| {
            ports
                .iter()
                .filter(|port| port.direction == Direction::Input)
                .position(|port| port.name == name)
        };
        Wiring {
            sound: input(plugin_audio::SOUND_IN),
            key: input(plugin_audio::KEY),
            notes: input(plugin_audio::NOTES),
            live: input(plugin_audio::LIVE),
            timeline: input(plugin_audio::TIMELINE),
        }
    }
}

/// A sandboxed plug-in's latency: what it plays now, and the most it may
/// grow to while it plays (a restart with another): how long a dry line
/// it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Latencies {
    pub now: u32,
    pub most: u32,
}

/// A sandboxed instance's sound ([`crate::SandboxHost`] makes it).
pub struct SandboxedProcessor {
    region: Region,
    ports: Vec<Port>,
    wiring: Wiring,
    /// Its main's pairs in and out ([`main_pairs`]).
    mains_in: Vec<usize>,
    mains_out: Vec<usize>,
    follow: Follow,
    latency: u32,
    deadline: Duration,
    /// The last block handed over.
    number: u32,
    /// The child hasn't finished block `number` yet.
    waiting: bool,
    pub(crate) offline: bool,
    /// Automation for the next block handed over.
    values: Vec<Value>,
    watch: Arc<Watch>,
    /// What the graph compensates it for (its latency, until it says).
    granted: u32,
    /// The sound in, kept long enough to pass it dry `granted` late.
    dry: DryLine,
}

/// The sound in, for each channel, in a ring as long as the longest
/// latency and a block.
struct DryLine {
    lines: Vec<Vec<f32>>,
    /// Where the next frame goes.
    at: usize,
}

impl DryLine {
    fn new(channels: u16, frames: usize) -> DryLine {
        DryLine {
            lines: (0..channels.max(1)).map(|_| vec![0.0; frames.max(1)]).collect(),
            at: 0,
        }
    }

    /// Keep `frames` of each channel of the main in (silence for one it
    /// hasn't): where they start.
    fn keep(&mut self, inputs: &Inputs<'_>, pairs: &[usize], frames: usize) -> usize {
        let start = self.at;
        for (channel, line) in self.lines.iter_mut().enumerate() {
            let len = line.len();
            let sound = main_channel(inputs, pairs, channel);
            for frame in 0..frames {
                line[(start + frame) % len] = sound.map_or(0.0, |sound| sound[frame]);
            }
        }
        self.at = (start + frames) % self.lines[0].len();
        start
    }

    /// Frame `frame` of the block kept at `start`, `delay` frames late.
    fn late(&self, channel: usize, start: usize, frame: usize, delay: usize) -> f32 {
        let line = &self.lines[channel.min(self.lines.len() - 1)];
        let len = line.len();
        line[(start + frame + len - delay.min(len - 1)) % len]
    }
}

impl SandboxedProcessor {
    /// The sound of the child serving `region`, with the graph `ports` its
    /// plug-in has (`plugin_audio::ports_for`), its `latency` (and the most
    /// it may grow to, for the dry line), and how long the audio thread
    /// waits for a block.
    pub fn new(
        region: Region,
        ports: impl Into<Vec<Port>>,
        latency: Latencies,
        deadline: Duration,
        watch: Arc<Watch>,
    ) -> SandboxedProcessor {
        let shape = region.shape();
        let ports = ports.into();
        SandboxedProcessor {
            mains_in: main_pairs(&ports, Direction::Input, plugin_audio::SOUND_IN),
            mains_out: main_pairs(&ports, Direction::Output, plugin_audio::SOUND_OUT),
            granted: latency.now,
            dry: DryLine::new(shape.channels, latency.most.max(latency.now) as usize + shape.max_frames as usize),
            number: region.posted(),
            region,
            wiring: Wiring::of(&ports),
            ports,
            follow: Follow::default(),
            latency: latency.now,
            deadline,
            waiting: false,
            offline: false,
            values: Vec::with_capacity(VALUES),
            watch,
        }
    }

    /// The block written to the region and handed to the child.
    fn post(&mut self, block: &Block, inputs: &Inputs<'_>, frames: u32) {
        self.region.write_header(&Header {
            frames,
            rate: block.rate.hz(),
            start: block.start,
            live: !self.offline,
        });
        self.write_runs(inputs, frames);
        for channel in 0..usize::from(self.region.shape().channels) {
            match main_channel(inputs, &self.mains_in, channel) {
                Some(sound) => self.region.write_channel(Lane::In, channel, &sound[..frames as usize]),
                None => self.region.silence_channel(Lane::In, channel, frames as usize),
            }
        }
        if let Some(port) = self.wiring.key {
            self.write_lane(Lane::Key, inputs.get::<Audio>(port), frames as usize);
        }
        // The track's notes and the live ones, merged in time order, each
        // carrying whether it's live.
        let notes = self.wiring.notes.and_then(|port| inputs.get::<Midi>(port));
        let live = self.wiring.live.and_then(|port| inputs.get::<Midi>(port));
        let mut track = notes
            .into_iter()
            .flat_map(|notes| notes.iter())
            .map(|note| (note, false))
            .peekable();
        let mut played = live.into_iter().flat_map(|notes| notes.iter()).map(|note| (note, true)).peekable();
        let merged = std::iter::from_fn(move || match (track.peek(), played.peek()) {
            (Some((a, _)), Some((b, _))) if b.offset < a.offset => played.next(),
            (Some(_), _) => track.next(),
            (None, _) => played.next(),
        });
        self.region.write_notes(merged);
        self.region.write_values(&self.values);
        self.values.clear();
        self.number = self.number.wrapping_add(1);
        self.region.post(self.number);
    }

    /// `sound` into the region's `lane`, a channel it lacks silent.
    fn write_lane(&self, lane: Lane, sound: Option<&audio::AudioBuffer>, frames: usize) {
        for channel in 0..usize::from(self.region.shape().channels) {
            match sound.filter(|sound| channel < sound.channels()) {
                Some(sound) => self.region.write_channel(lane, channel, &sound.channel(channel)[..frames]),
                None => self.region.silence_channel(lane, channel, frames),
            }
        }
    }

    /// Every run of the block's timeline, as this side follows it. It saw
    /// every block, so a child that missed some still hears where the song
    /// is, and each run (a locate or a loop wrap starts one) reaches the
    /// child's plug-in as it would in the engine.
    fn write_runs(&mut self, inputs: &Inputs<'_>, frames: u32) {
        let Some(timeline) = self.wiring.timeline.and_then(|port| inputs.get::<Timeline>(port)) else {
            return self.region.set_runs(0);
        };
        let region = &self.region;
        let mut count = 0;
        self.follow.block(timeline, frames, |run| {
            region.write_run(
                count,
                &TimelineEvent {
                    offset: run.offset,
                    position: run.position,
                    playing: run.playing,
                    bpm: run.bpm,
                    quarters_past: run.quarters_past,
                    metronome: run.metronome,
                    rate: run.rate,
                    fraction: run.fraction,
                    meter: run.meter,
                    looping: run.looping,
                },
            );
            count += 1;
        });
        region.set_runs(count);
    }

    /// Follow a block that isn't handed over, so the next one that is
    /// carries the song's place, not the place the child last heard.
    fn skip_timeline(&mut self, inputs: &Inputs<'_>, frames: u32) {
        if let Some(timeline) = self.wiring.timeline.and_then(|port| inputs.get::<Timeline>(port)) {
            self.follow.block(timeline, frames, |_| {});
        }
    }

    /// Wait until the child finishes the block handed over, or the
    /// deadline: a spin for [`SPIN`], then sleeps on the region.
    fn wait(&self) -> bool {
        let started = Instant::now();
        loop {
            for _ in 0..64 {
                if self.region.done() == self.number {
                    return true;
                }
                std::hint::spin_loop();
            }
            let waited = started.elapsed();
            if waited >= self.deadline || self.watch.is_dead() {
                return false;
            }
            if waited >= SPIN {
                let done = self.region.done();
                if done == self.number {
                    return true;
                }
                self.region
                    .sleep_while_done_is(done, (self.deadline - waited).min(Duration::from_millis(10)));
            }
        }
    }

    /// Each channel of the main out (`take(channel, its buffer)`).
    fn each_out(&self, outputs: &mut Outputs<'_>, mut take: impl FnMut(usize, &mut [f32])) {
        for (pair, port) in self.mains_out.iter().enumerate() {
            let Some(out) = outputs.get_mut::<Audio>(*port) else { continue };
            for (side, buffer) in out.channels_mut().enumerate() {
                take(2 * pair + side, buffer);
            }
        }
    }

    /// The child's sound into the graph's output.
    fn take(&self, outputs: &mut Outputs<'_>, frames: usize) {
        let channels = usize::from(self.region.shape().channels);
        self.each_out(outputs, |channel, buffer| {
            let frames = frames.min(buffer.len());
            if channel < channels {
                self.region.read_channel(Lane::Out, channel, &mut buffer[..frames]);
            } else {
                buffer[..frames].fill(0.0);
            }
        });
    }

    /// The sound in, as the output, as late as the graph compensates the
    /// slot for; silence with none (an instrument).
    fn dry(&self, kept: usize, outputs: &mut Outputs<'_>, frames: usize) {
        if self.wiring.sound.is_none() {
            return;
        }
        self.each_out(outputs, |channel, buffer| {
            for (frame, sample) in buffer.iter_mut().enumerate().take(frames) {
                *sample = self.dry.late(channel, kept, frame, self.granted as usize);
            }
        });
    }

    fn late(&self, kept: usize, outputs: &mut Outputs<'_>, frames: usize) {
        self.watch.late.fetch_add(1, Ordering::Relaxed);
        self.dry(kept, outputs, frames);
    }
}

impl Processor for SandboxedProcessor {
    fn name(&self) -> &'static str {
        "sandboxed plug-in"
    }

    fn ports(&self) -> &[Port] {
        &self.ports
    }

    fn latency(&self) -> u32 {
        self.latency
    }

    /// The child's processor is told before its next block; dry passes are
    /// this late from now on.
    fn compensate(&mut self, frames: u32) {
        self.granted = frames;
        self.region.grant(frames);
    }

    fn automation(&self, _: u32) -> processor::Automation {
        processor::Automation::Steps(processor::HOSTED_STEP)
    }

    /// Sent with the next block handed over; a value whose time has passed
    /// by then lands on that block's first frame.
    fn automate(&mut self, at: u64, index: u32, value: f64) {
        if self.values.len() < self.values.capacity() {
            self.values.push(Value { at, index, value });
        } else {
            self.watch.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let frames = block.frames.min(self.region.shape().max_frames);
        let kept = self.dry.keep(inputs, &self.mains_in, frames as usize);
        if self.watch.is_dead() || (self.offline && self.watch.first_dry.load(Ordering::Relaxed) != 0) {
            if self.offline {
                self.watch
                    .first_dry
                    .compare_exchange(0, block.start.saturating_add(1), Ordering::Release, Ordering::Relaxed)
                    .ok();
            }
            self.skip_timeline(inputs, frames);
            return self.dry(kept, outputs, frames as usize);
        }
        if self.waiting {
            if self.region.done() != self.number {
                self.skip_timeline(inputs, frames);
                return self.late(kept, outputs, frames as usize);
            }
            self.waiting = false;
        }
        self.post(block, inputs, frames);
        if self.wait() {
            self.take(outputs, frames as usize);
        } else {
            if self.offline {
                // Never splice a recovered processor with stale state into a print.
                self.watch.first_dry.store(block.start.saturating_add(1), Ordering::Release);
            }
            self.waiting = true;
            self.late(kept, outputs, frames as usize);
        }
    }
}
