//! A sandboxed plug-in's sound, as the engine's graph holds it: each block
//! is written to the [`Region`] and handed to the child, and the audio
//! thread spins until the child is done or a fixed deadline passes.
//!
//! - **Late:** the block passes its sound dry, and the child gets no new
//!   block until it has finished the one it has (its late sound is thrown
//!   away). Every late block is counted ([`Watch::late`]).
//! - **Dead** (the host saw the child exit, [`Watch::die`]): every block
//!   passes dry at once, with no waiting.
//!
//! `process` allocates nothing, takes no lock and makes no system call: it
//! spins on the region's counters and reads the monotonic clock (a vDSO
//! read on Linux, `mach_absolute_time` on macOS) every few spins.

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

use crate::region::{Header, Region, VALUES, Value};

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
    pub notes: Option<usize>,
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
            notes: input(plugin_audio::NOTES),
            timeline: input(plugin_audio::TIMELINE),
        }
    }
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
}

impl SandboxedProcessor {
    /// The sound of the child serving `region`, with the graph `ports` its
    /// plug-in has (`plugin_audio::ports_for`), its `latency`, and how long
    /// the audio thread waits for a block.
    pub fn new(region: Region, ports: &'static [Port], latency: u32, deadline: Duration, watch: Arc<Watch>) -> SandboxedProcessor {
        SandboxedProcessor {
            number: region.posted(),
            region,
            wiring: Wiring::of(ports),
            ports,
            follow: Follow::default(),
            latency,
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
        for channel in 0..usize::from(self.region.shape().channels) {
            match sound.filter(|sound| channel < sound.channels()) {
                Some(sound) => self.region.write_channel(false, channel, &sound.channel(channel)[..frames as usize]),
                None => self.region.silence_channel(false, channel, frames as usize),
            }
        }
        let notes = self.wiring.notes.and_then(|port| inputs.get::<Midi>(port));
        self.region.write_notes(notes.into_iter().flat_map(|notes| notes.iter()));
        self.region.write_values(&self.values);
        self.values.clear();
        self.number = self.number.wrapping_add(1);
        self.region.post(self.number);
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
            self.region.read_channel(true, channel, &mut buffer[..frames]);
        }
    }

    /// The sound in, untouched, as the output; silence with none.
    fn dry(&self, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>, frames: usize) {
        let sound = self.wiring.sound.and_then(|port| inputs.get::<Audio>(port));
        let (Some(sound), Some(out)) = (sound.filter(|sound| sound.channels() > 0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for (channel, buffer) in out.channels_mut().enumerate() {
            let from = sound.channel(channel.min(sound.channels() - 1));
            let frames = frames.min(buffer.len()).min(from.len());
            buffer[..frames].copy_from_slice(&from[..frames]);
        }
    }

    fn late(&self, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>, frames: usize) {
        self.watch.late.fetch_add(1, Ordering::Relaxed);
        self.dry(inputs, outputs, frames);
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
        if self.watch.is_dead() {
            self.skip_timeline(inputs, frames);
            return self.dry(inputs, outputs, frames as usize);
        }
        if self.waiting {
            if self.region.done() != self.number {
                self.skip_timeline(inputs, frames);
                return self.late(inputs, outputs, frames as usize);
            }
            self.waiting = false;
        }
        self.post(block, inputs, frames);
        if self.wait() {
            self.take(outputs, frames as usize);
        } else {
            self.waiting = true;
            self.late(inputs, outputs, frames as usize);
        }
    }
}
