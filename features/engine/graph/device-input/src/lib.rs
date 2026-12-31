//! The sound card's input in the graph: a track's monitored input enters
//! its track where a player's sound does, so it's heard through the
//! track's effects, fader and routing (old Studio's and REAPER's input
//! monitoring), not straight at the outlet.
//!
//! Two parts, made together by [`device_input`]:
//! - [`InputWriter`], for the device callback: each block's input copied
//!   into a block of shared samples before the graph runs.
//! - [`TrackInput`], one processor per monitored track: its input channel
//!   from that block, on both sides of its `out`, while it's heard: always
//!   with monitoring on; on auto, while recording or while the transport is
//!   stopped (tape style: the contract's `hears_input`), read from its
//!   `timeline`. Silent otherwise.
//!
//! Nothing here allocates, locks or waits: the block is made with room
//! for every input channel at the graph's longest block, and the samples
//! are atomics (written by the callback, read by the graph, which the
//! callback runs after writing).

use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

use audio::{Audio, AudioBuffer};
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;
use transport::{Follow, Timeline};

/// One block of the device's input, shared.
struct Shared {
    /// `channels × max_frames` samples (`f32` bits), channel after channel.
    samples: Box<[AtomicU32]>,
    channels: usize,
    max_frames: usize,
    /// How many frames the last block wrote.
    frames: AtomicU32,
    /// Each channel's loudest sample (`f32` bits) since it was last read:
    /// what an input meter shows.
    peaks: Box<[AtomicU32]>,
}

/// The device callback's end.
pub struct InputWriter(Arc<Shared>);

/// What a track's input node reads from. Cloned for each node.
#[derive(Clone)]
pub struct InputReader(Arc<Shared>);

/// The device's input for `channels` channels in blocks of up to
/// `max_frames`: the callback's end, and the nodes'.
#[must_use]
pub fn device_input(channels: usize, max_frames: usize) -> (InputWriter, InputReader) {
    let shared = Arc::new(Shared {
        samples: (0..channels * max_frames).map(|_| AtomicU32::new(0)).collect(),
        channels,
        max_frames,
        frames: AtomicU32::new(0),
        peaks: (0..channels).map(|_| AtomicU32::new(0)).collect(),
    });
    (InputWriter(Arc::clone(&shared)), InputReader(shared))
}

impl InputWriter {
    /// The first `frames` of `input` (its channels past the device's
    /// count are left out, missing ones are silence). Real-time safe.
    pub fn write(&mut self, frames: u32, input: &AudioBuffer) {
        let shared = &self.0;
        let frames = (frames as usize).min(shared.max_frames);
        for channel in 0..shared.channels {
            let at = channel * shared.max_frames;
            let source = (channel < input.channels()).then(|| input.channel(channel));
            let mut peak = 0.0_f32;
            for frame in 0..frames {
                let sample = source.and_then(|source| source.get(frame)).copied().unwrap_or(0.0);
                shared.samples[at + frame].store(sample.to_bits(), Ordering::Relaxed);
                peak = peak.max(sample.abs());
            }
            // Of numbers that aren't negative, the greater has the greater bits.
            shared.peaks[channel].fetch_max(peak.to_bits(), Ordering::Relaxed);
        }
        shared.frames.store(frames as u32, Ordering::Release);
    }
}

impl InputReader {
    /// Frame `frame` of input `channel` in the block last written; silence
    /// for a channel the device hasn't or a frame past the block.
    fn sample(&self, channel: usize, frame: usize, frames: usize) -> f32 {
        let shared = &self.0;
        if channel >= shared.channels || frame >= frames {
            return 0.0;
        }
        f32::from_bits(shared.samples[channel * shared.max_frames + frame].load(Ordering::Relaxed))
    }

    /// Each channel's loudest sample since this was last asked, and
    /// counting afresh: for one meter, read as often as it's drawn.
    #[must_use]
    pub fn take_peaks(&self) -> Vec<f32> {
        self.0
            .peaks
            .iter()
            .map(|peak| f32::from_bits(peak.swap(0, Ordering::Relaxed)))
            .collect()
    }

    fn frames(&self) -> usize {
        self.0.frames.load(Ordering::Acquire) as usize
    }
}

/// When a track's input is heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Heard {
    #[default]
    Never,
    Always,
    /// Only while the transport is stopped.
    WhileStopped,
}

/// Which input a track takes and when it's heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hearing {
    /// The device's input channel, from 0: the left of a pair.
    pub channel: u32,
    /// A stereo pair: the left side hears `channel`, the right the next.
    /// One channel: both sides hear it.
    pub pair: bool,
    pub heard: Heard,
}

/// A track's input in the graph.
#[architect::processor(name = "track input")]
pub struct TrackInput {
    /// Taken at a block's start.
    #[value]
    hearing: Hearing,
    reader: InputReader,
    follow: Follow,
}

const PORTS: &[Port] = &[Port::input::<Timeline>("timeline"), Port::output::<Audio>("out")];

impl TrackInput {
    /// A track's input from `reader`, as `hearing` says.
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    #[must_use]
    pub fn new(reader: InputReader, hearing: Hearing) -> (TrackInputController, TrackInputProcessor) {
        TrackInput::pair(hearing, reader, Follow::default())
    }
}

impl TrackInputController {
    /// Take `hearing` from the next block on. Never waits.
    pub fn follow(&self, hearing: Hearing) {
        self.set_hearing(hearing);
    }
}

impl Processor for TrackInputProcessor {
    fn name(&self) -> &'static str {
        "track input"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let hearing = *self.hearing.read();
        let mut playing = false;
        if let Some(timeline) = inputs.get::<Timeline>(0) {
            let mut first = true;
            self.follow.block(timeline, block.frames, |run| {
                if first {
                    playing = run.playing;
                    first = false;
                }
            });
        }
        let heard = match hearing.heard {
            Heard::Always => true,
            Heard::WhileStopped => !playing,
            Heard::Never => false,
        };
        let Some(out) = outputs.get_mut::<Audio>(0) else { return };
        // Not heard: silence (a frame past what was written, too).
        let written = if heard { self.reader.frames() } else { 0 };
        let frames = (block.frames as usize).min(out.frames());
        for (at, side) in out.channels_mut().enumerate() {
            let channel = hearing.channel as usize + usize::from(hearing.pair && at % 2 == 1);
            for (frame, sample) in side[..frames].iter_mut().enumerate() {
                *sample = self.reader.sample(channel, frame, written);
            }
        }
    }
}

#[cfg(test)]
mod tests;
