//! A sandboxed plug-in's sound, as the engine's graph holds it: each block
//! is written to the [`Region`] and handed to the child, and the audio
//! thread spins until the child is done or a fixed deadline passes.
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
//! `mach_absolute_time` on macOS) every few spins. Its one system call is
//! the wake a post makes when the child sleeps waiting for a block (a
//! futex or `__ulock` wake, which never blocks).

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

/// What the audio thread and the host share about one sandboxed instance.
#[derive(Debug, Default)]
pub struct Watch {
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
    ports: &'static [Port],
    wiring: Wiring,
    follow: Follow,
    latency: u32,
    deadline: Duration,
    /// The last block handed over.
    number: u32,
    /// The child hasn't finished block `number` yet.
    waiting: bool,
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

    /// Keep `frames` of `sound` (silence for none): where they start.
    fn keep(&mut self, sound: Option<&audio::AudioBuffer>, frames: usize) -> usize {
        let start = self.at;
        for (channel, line) in self.lines.iter_mut().enumerate() {
            let len = line.len();
            for frame in 0..frames {
                line[(start + frame) % len] = sound
                    .filter(|sound| sound.channels() > 0)
                    .map_or(0.0, |sound| sound.channel(channel.min(sound.channels() - 1))[frame]);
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
    pub fn new(region: Region, ports: &'static [Port], latency: Latencies, deadline: Duration, watch: Arc<Watch>) -> SandboxedProcessor {
        let shape = region.shape();
        SandboxedProcessor {
            granted: latency.now,
            dry: DryLine::new(shape.channels, latency.most.max(latency.now) as usize + shape.max_frames as usize),
            number: region.posted(),
            region,
            wiring: Wiring::of(ports),
            ports,
            follow: Follow::default(),
            latency: latency.now,
            deadline,
            waiting: false,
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
        });
        self.write_runs(inputs, frames);
        let sound = self.wiring.sound.and_then(|port| inputs.get::<Audio>(port));
        self.write_lane(Lane::In, sound, frames as usize);
        if let Some(port) = self.wiring.key {
            self.write_lane(Lane::Key, inputs.get::<Audio>(port), frames as usize);
        }
        // The track's notes and the live ones, merged in time order, each
        // carrying whether it's live.
        let notes = self.wiring.notes.and_then(|port| inputs.get::<Midi>(port));
        let live = self.wiring.live.and_then(|port| inputs.get::<Midi>(port));
        let mut track = notes.into_iter().flat_map(|notes| notes.iter()).map(|note| (note, false)).peekable();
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

    /// Spin until the child finishes the block handed over, or the deadline.
    fn wait(&self) -> bool {
        let started = Instant::now();
        loop {
            for _ in 0..64 {
                if self.region.done() == self.number {
                    return true;
                }
                std::hint::spin_loop();
            }
            if started.elapsed() >= self.deadline {
                return false;
            }
        }
    }

    /// The child's sound into the graph's output.
    fn take(&self, outputs: &mut Outputs<'_>, frames: usize) {
        let Some(out) = outputs.get_mut::<Audio>(0) else { return };
        for (channel, buffer) in out.channels_mut().enumerate() {
            let frames = frames.min(buffer.len());
            self.region.read_channel(Lane::Out, channel, &mut buffer[..frames]);
        }
    }

    /// The sound in, as the output, as late as the graph compensates the
    /// slot for; silence with none (an instrument).
    fn dry(&self, kept: usize, outputs: &mut Outputs<'_>, frames: usize) {
        if self.wiring.sound.is_none() {
            return;
        }
        let Some(out) = outputs.get_mut::<Audio>(0) else { return };
        for (channel, buffer) in out.channels_mut().enumerate() {
            for (frame, sample) in buffer.iter_mut().enumerate().take(frames) {
                *sample = self.dry.late(channel, kept, frame, self.granted as usize);
            }
        }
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
        self.ports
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
        let sound = self.wiring.sound.and_then(|port| inputs.get::<Audio>(port));
        let kept = self.dry.keep(sound, frames as usize);
        if self.watch.is_dead() {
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
            self.waiting = true;
            self.late(kept, outputs, frames as usize);
        }
    }
}
