//! The audio thread's half: what comes in, captured onto the writer's
//! rings, and heard when monitoring says.
//!
//! - [`InputTap`] is the device callback's end: each block's input pushed
//!   onto a lock-free ring just before the graph runs, on the same thread.
//!   (The graph has no input node yet; this taps the device in the
//!   assembly meanwhile.)
//! - [`Capture`] is a processor in the graph, after the transport: it
//!   follows the timeline port, takes the block's input off the tap, and
//!   while armed writes every frame whose playhead is inside the
//!   recording's window onto the writer's rings: the samples, then a header
//!   saying where they sit. It also plays the inputs the monitoring hears
//!   into its `monitor` output.
//!
//! Nothing here allocates, locks, waits or touches a file: every buffer is
//! made when the pair is, the commands come on a lock-free queue, and a
//! block that doesn't fit the writer's ring is written as a header saying
//! so (the writer keeps the file in time with silence) and counted.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use ::audio::{Audio, AudioBuffer};
use architect::rt::CommandReceiver;
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;
use transport::{Follow, Run, Timeline};

/// The most input channels one recording captures.
pub const MAX_CHANNELS: usize = 64;
/// The most inputs the monitoring follows.
pub const MAX_MONITORED: usize = 64;
/// The most timeline runs in one block (a loop wrapping in it makes two).
const MAX_RUNS: usize = 8;

/// The callback's end of the input ring.
pub struct InputTap {
    ring: rtrb::Producer<f32>,
    channels: usize,
}

impl InputTap {
    /// The first `frames` of `input`, interleaved onto the ring; nothing if
    /// there's no room (no capture is taking them). Real-time safe.
    pub fn push(&mut self, frames: u32, input: &AudioBuffer) {
        let frames = (frames as usize).min(input.frames());
        let channels = self.channels;
        if channels == 0 {
            return;
        }
        let Ok(chunk) = self.ring.write_chunk_uninit(frames * channels) else {
            return;
        };
        // Publish one complete block, including silence for missing channels.
        chunk.fill_from_iter((0..frames).flat_map(|frame| {
            (0..channels).map(move |channel| {
                if channel < input.channels() {
                    input.channel(channel)[frame]
                } else {
                    0.
                }
            })
        }));
    }
}

/// The capture's end of the input ring.
pub(crate) struct TapOut {
    ring: rtrb::Consumer<f32>,
    channels: usize,
}

impl TapOut {
    /// This block's `frames` into `into`: the newest pushed, anything older
    /// (from before a capture existed) dropped. Silent if none came.
    fn take(&mut self, frames: u32, into: &mut AudioBuffer) {
        let frames = frames as usize;
        for channel in into.channels_mut() {
            channel[..frames].fill(0.0);
        }
        if self.channels == 0 {
            return;
        }
        let wanted = frames * self.channels;
        while self.ring.slots() > wanted {
            let _ = self.ring.pop();
        }
        let have = self.ring.slots() / self.channels;
        for frame in 0..have.min(frames) {
            for channel in 0..self.channels {
                let sample = self.ring.pop().unwrap_or(0.0);
                if let Some(to) = into.channels_mut().nth(channel) {
                    to[frame] = sample;
                }
            }
        }
    }
}

pub(crate) fn tap(channels: u16, block_frames: u32) -> (InputTap, TapOut) {
    let channels = usize::from(channels);
    let (ring, out) = rtrb::RingBuffer::new((2 * block_frames as usize * channels).max(1));
    (InputTap { ring, channels }, TapOut { ring: out, channels })
}

/// A MIDI message as it came, for whoever wants what was just played.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Heard {
    /// The device clock's frame.
    pub frame: u64,
    pub slot: u16,
    pub bytes: [u8; 3],
    /// The timeline's, when it was playing.
    pub at: Option<i64>,
}

/// What a recording captures, as the audio thread takes it: `Copy`, so a
/// command carrying it never allocates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Plan {
    pub epoch: u64,
    /// The window on the timeline, in frames: from `from` up to `to`.
    pub from: i64,
    pub to: i64,
    /// Played up to from before `from`: until the playhead has been there,
    /// it's still where the recording was started.
    pub lead: bool,
    /// Which input channels, in the order they're interleaved.
    pub channels: [u16; MAX_CHANNELS],
    pub count: u8,
    pub midi: bool,
}

/// How one input is heard, as the audio thread takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Monitor {
    pub channel: u16,
    /// 0 off, 1 on, 2 auto (heard when stopped or recording).
    pub mode: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Command {
    Arm(Plan),
    /// Write no more: from the next block on, or from frame `at` of the
    /// device's clock.
    Disarm {
        epoch: u64,
        at: Option<u64>,
    },
    Monitor {
        inputs: [Monitor; MAX_MONITORED],
        count: u8,
    },
}

/// What the capture writes ahead of each run of samples on the ring.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Piece {
    /// `frames` frames of `channels` interleaved samples on the sample ring
    /// (or, `dropped`, none: there was no room), the first on timeline
    /// frame `at`.
    Frames {
        epoch: u64,
        at: i64,
        frames: u32,
        channels: u8,
        dropped: bool,
    },
    /// A MIDI message from input slot `slot`, on timeline frame `at`.
    Midi { epoch: u64, at: i64, slot: u16, bytes: [u8; 3] },
}

/// What the control side, the capture and the writer share.
#[derive(Default)]
pub(crate) struct Shared {
    /// The last command epoch the capture has applied.
    pub seen: AtomicU64,
    /// The writer failed: the recording should be stopped. What's captured
    /// goes on till then (the MIDI is in no file).
    pub failed: AtomicBool,
    /// Frames that had no room on the ring (written as silence).
    pub dropped: AtomicU64,
    /// Headers that had no room: their frames are lost from the file.
    pub lost: AtomicU64,
    /// The most frames that have waited on the ring at once.
    pub high_water: AtomicU64,
}

/// MIDI arriving for the recorder: the device clock's frame it came on, and
/// the message. Its producer is [`crate::MidiIn`].
pub(crate) type MidiOut = rtrb::Consumer<(u64, u16, [u8; 3])>;

const PORTS: &[Port] = &[Port::input::<Timeline>("timeline"), Port::output::<Audio>("monitor")];

/// A rate this near 1 is a clock being followed, pulled to it: recorded as
/// it's heard, sample for sample.
pub(crate) const PULL: f64 = 0.02;

/// The capture: a processor in the graph, after the transport.
pub struct Capture {
    pub(crate) commands: CommandReceiver<Command>,
    pub(crate) tap: TapOut,
    pub(crate) midi: MidiOut,
    /// Every message on to the control side; one with no room is let go.
    pub(crate) heard: rtrb::Producer<Heard>,
    pub(crate) input: AudioBuffer,
    /// What's kept of the armed inputs with nothing recording.
    pub(crate) before: crate::before::Listens,
    pub(crate) receive: rtrb::Consumer<Rings>,
    pub(crate) rings: Option<Rings>,
    pub(crate) shared: Arc<Shared>,
    pub(crate) plan: Option<Plan>,
    /// The clock's frame the plan ends at, when it's cut there.
    pub(crate) cut: Option<u64>,
    pub(crate) monitors: [Monitor; MAX_MONITORED],
    pub(crate) monitored: usize,
    pub(crate) follow: Follow,
    pub(crate) runs: [Option<Run>; MAX_RUNS],
    /// The ring's size in samples, for the high-water mark.
    pub(crate) capacity: usize,
}

pub(crate) struct Rings {
    pub(crate) samples: rtrb::Producer<f32>,
    pub(crate) pieces: rtrb::Producer<Piece>,
}

impl Capture {
    fn apply(&mut self, command: Command) {
        match command {
            Command::Arm(plan) => {
                // Published by start before the first Arm. Move the two
                // handles once, without allocating or freeing in a block.
                if self.rings.is_none() {
                    self.rings = self.receive.pop().ok();
                }
                (self.plan, self.cut) = (Some(plan), None);
                self.shared.seen.store(crate::armed_mark(plan.epoch), Ordering::Release);
            }
            Command::Disarm { epoch, at: Some(at) } if self.plan.is_some_and(|plan| plan.epoch == epoch) => self.cut = Some(at),
            Command::Disarm { epoch, .. } => {
                if self.plan.is_some_and(|plan| plan.epoch == epoch) {
                    (self.plan, self.cut) = (None, None);
                }
                self.shared.seen.store(crate::disarmed_mark(epoch), Ordering::Release);
            }
            Command::Monitor { inputs, count } => {
                self.monitors = inputs;
                self.monitored = usize::from(count).min(MAX_MONITORED);
            }
        }
    }

    /// A run at practice speed onto the ring as the timeline has it, a tape
    /// run slow: each timeline sample it passes, read from the input between
    /// the frames either side. Played at any speed the take then sits where
    /// it was played. `within`: the frames of it before the recording's cut.
    fn write_at_speed(&mut self, plan: &Plan, run: &Run, within: u32) {
        let (first, end) = (run.reach(0).max(plan.from), run.reach(run.frames.min(within)).min(plan.to));
        if first >= end {
            return;
        }
        let (channels, count) = (usize::from(plan.count), (end - first) as u32);
        let Some(rings) = &mut self.rings else { return };
        let room = rings.samples.slots() >= count as usize * channels;
        if room {
            for sample in first..end {
                let at = ((sample as f64 - run.exact(0)) / run.rate).clamp(0.0, f64::from(run.frames - 1));
                let (whole, part) = (at as usize, at.fract() as f32);
                for &channel in &plan.channels[..channels] {
                    let heard = if usize::from(channel) < self.input.channels() {
                        let input = self.input.channel(usize::from(channel));
                        let before = input[run.offset as usize + whole];
                        let after = input[run.offset as usize + (whole + 1).min(run.frames as usize - 1)];
                        before + (after - before) * part
                    } else {
                        0.0
                    };
                    let _ = rings.samples.push(heard);
                }
            }
        } else {
            self.shared.dropped.fetch_add(u64::from(count), Ordering::Relaxed);
        }
        self.say(plan, first, count, room);
    }

    /// The frames of `run` inside `plan`'s window: (first frame in the
    /// block, timeline frame, how many).
    fn window(plan: &Plan, run: &Run) -> Option<(u32, i64, u32)> {
        if !run.playing || run.frames == 0 {
            return None;
        }
        let first = run.position.0;
        let start = first.max(plan.from);
        let end = (first + i64::from(run.frames)).min(plan.to);
        (start < end).then(|| ((start - first) as u32 + run.offset, start, (end - start) as u32))
    }

    fn write(&mut self, plan: &Plan, offset: u32, at: i64, frames: u32) {
        let channels = usize::from(plan.count);
        let Some(rings) = &mut self.rings else { return };
        let room = rings.samples.slots() >= frames as usize * channels;
        if room {
            for frame in offset as usize..(offset + frames) as usize {
                for &channel in &plan.channels[..channels] {
                    let sample = if usize::from(channel) < self.input.channels() {
                        self.input.channel(usize::from(channel))[frame]
                    } else {
                        0.0
                    };
                    let _ = rings.samples.push(sample);
                }
            }
        } else {
            self.shared.dropped.fetch_add(u64::from(frames), Ordering::Relaxed);
        }
        self.say(plan, at, frames, room);
    }

    /// The header of what `write` put on the ring (`room`: or had none for).
    fn say(&mut self, plan: &Plan, at: i64, frames: u32, room: bool) {
        let channels = usize::from(plan.count);
        let piece = Piece::Frames {
            epoch: plan.epoch,
            at,
            frames,
            channels: plan.count,
            dropped: !room,
        };
        let Some(rings) = &mut self.rings else { return };
        if rings.pieces.push(piece).is_err() {
            self.shared.lost.fetch_add(u64::from(frames), Ordering::Relaxed);
        }
        let waiting = ((self.capacity - rings.samples.slots()) / channels.max(1)) as u64;
        self.shared.high_water.fetch_max(waiting, Ordering::Relaxed);
    }
}

impl Processor for Capture {
    fn name(&self) -> &'static str {
        "recorder"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        while let Some(command) = self.commands.pop() {
            self.apply(command);
        }
        let frames = (block.frames as usize).min(self.input.frames()) as u32;
        // The device pushes before Arm arrives. Decide only here, so the
        // first monitored or recorded block still gets its live input.
        if self.before.refresh() || self.plan.is_some() || self.monitors[..self.monitored].iter().any(|m| m.mode != 0) {
            self.tap.take(frames, &mut self.input);
        } else {
            let pending = self.tap.ring.slots();
            if pending > 0
                && let Ok(chunk) = self.tap.ring.read_chunk(pending)
            {
                chunk.commit_all();
            }
        }

        // Where each frame of the block sits on the timeline.
        self.runs = [None; MAX_RUNS];
        let mut count = 0;
        if let Some(timeline) = inputs.get::<Timeline>(0) {
            let runs = &mut self.runs;
            self.follow.block(timeline, frames, |run| {
                if count < MAX_RUNS {
                    runs[count] = Some(run);
                    count += 1;
                }
            });
        }

        if let Some(plan) = self.plan.as_mut().filter(|plan| plan.lead) {
            let from = plan.from;
            plan.lead = !self.runs[..count].iter().flatten().any(|run| run.playing && run.position.0 < from);
        }
        let capturing = self.plan.filter(|plan| !plan.lead);
        // The block as far as the recording goes, when it's cut in it.
        let until = self.cut.unwrap_or(u64::MAX);
        let last = until.saturating_sub(block.start).min(u64::from(frames)) as u32;
        if let Some(plan) = capturing {
            for n in 0..count {
                let Some(run) = self.runs[n] else { continue };
                if run.playing && run.frames > 0 && (run.rate - 1.0).abs() > PULL {
                    self.write_at_speed(&plan, &run, last.saturating_sub(run.offset));
                    continue;
                }
                if let Some((offset, at, length)) = Capture::window(&plan, &run)
                    && offset < last
                {
                    self.write(&plan, offset, at, length.min(last - offset));
                }
            }
        }

        self.before.block(
            block.start,
            &self.input,
            self.runs[..count].iter().flatten(),
            capturing.map(|plan| plan.from..plan.to),
        );

        // MIDI, placed by the run its frame falls in.
        // Only what came by this block's end: later ones wait their block.
        while let Ok(&(frame, slot, bytes)) = self.midi.peek() {
            if frame >= block.end() {
                break;
            }
            let _ = self.midi.pop();
            let offset = frame.saturating_sub(block.start).min(u64::from(frames.saturating_sub(1))) as u32;
            let run = self.runs[..count]
                .iter()
                .flatten()
                .find(|run| (run.offset..run.offset + run.frames).contains(&offset))
                .filter(|run| run.playing);
            let at = run.map(|run| run.reach(offset - run.offset));
            let _ = self.heard.push(Heard { frame, slot, bytes, at });
            let Some(plan) = capturing.filter(|plan| plan.midi && frame < until) else {
                continue;
            };
            let Some(at) = at else { continue };
            if (plan.from..plan.to).contains(&at)
                && let Some(rings) = &mut self.rings
                && rings
                    .pieces
                    .push(Piece::Midi {
                        epoch: plan.epoch,
                        at,
                        slot,
                        bytes,
                    })
                    .is_err()
            {
                self.shared.lost.fetch_add(1, Ordering::Relaxed);
            }
        }

        if let Some(plan) = self.plan.filter(|_| until <= block.end()) {
            (self.plan, self.cut) = (None, None);
            self.shared.seen.store(crate::disarmed_mark(plan.epoch), Ordering::Release);
        }

        // What's heard: an input on, or on auto while stopped or recording.
        let playing = self.runs[0].is_some_and(|run| run.playing);
        let recording = self.plan.is_some();
        if let Some(out) = outputs.get_mut::<Audio>(0) {
            for monitor in &self.monitors[..self.monitored] {
                let heard = match monitor.mode {
                    1 => true,
                    2 => recording || !playing,
                    _ => false,
                };
                let channel = usize::from(monitor.channel);
                if !heard || channel >= self.input.channels() {
                    continue;
                }
                let input = &self.input.channel(channel)[..frames as usize];
                for to in out.channels_mut() {
                    for (to, from) in to[..frames as usize].iter_mut().zip(input) {
                        *to += from;
                    }
                }
            }
        }
    }
}
