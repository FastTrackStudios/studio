//! The child's half of the block exchange: it waits for a block in the
//! [`Region`], runs its plug-in's processor over it, writes the sound back
//! and says it's done.
//!
//! The child can wait as it likes (it's not the engine's audio thread): it
//! spins a little after each block, when the next is likeliest, then
//! yields, then sleeps on the region's `posted` once it has been idle a
//! while, woken by the next block's post (`Region::sleep_until_posted`).

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use audio::Audio;
use midi::Midi;
use processor::{Direction, Format, Processor, Rig};
use time::{Block, SampleRate};
use transport::Timeline;

use crate::{
    region::{Lane, NOTES, Region},
    sandboxed::{Wiring, main_pairs},
};

/// Idle this long and the child sleeps until a block is posted.
const SLEEP_AFTER: Duration = Duration::from_millis(2);
/// The longest it sleeps before it looks whether it should stop.
const LOOK_AT_STOP: Duration = Duration::from_millis(10);

/// A processor served from a region: its buffers, made once.
pub struct Served {
    processor: Box<dyn Processor>,
    rig: Rig,
    wiring: Wiring,
    /// Its main's pairs in and out (`sandboxed::main_pairs`).
    mains_in: Vec<usize>,
    mains_out: Vec<usize>,
    /// The last block run.
    number: u32,
    /// What the graph compensates the plug-in for, as last told it.
    granted: Option<u32>,
    scratch: Vec<f32>,
}

impl Served {
    /// Serve `processor` from `region`, starting after the last block finished
    /// (a block posted before the child started is run, not skipped).
    pub fn new(processor: Box<dyn Processor>, region: &Region) -> Served {
        let shape = region.shape();
        let format = Format {
            max_frames: shape.max_frames,
            channels: shape.channels,
            events: NOTES as u32,
        };
        Served {
            rig: Rig::new(&*processor, &format),
            wiring: Wiring::of(processor.ports()),
            mains_in: main_pairs(processor.ports(), Direction::Input, plugin_audio::SOUND_IN),
            mains_out: main_pairs(processor.ports(), Direction::Output, plugin_audio::SOUND_OUT),
            processor,
            number: region.done(),
            granted: None,
            scratch: vec![0.0; shape.max_frames as usize],
        }
    }

    /// Run the block the engine posted, if there's a new one: whether there
    /// was.
    pub fn run_posted(&mut self, region: &Region) -> bool {
        let posted = region.posted();
        if posted == self.number {
            return false;
        }
        let granted = region.granted();
        if let Some(frames) = granted.filter(|_| granted != self.granted) {
            self.processor.compensate(frames);
            self.granted = granted;
        }
        let header = region.header();
        let frames = header.frames as usize;
        self.rig.clear_inputs(header.frames);
        // The main's pairs from the lane's channels in order, the key apart.
        for (pair, port) in self.mains_in.iter().enumerate() {
            if let Some(sound) = self.rig.input::<Audio>(*port) {
                for side in 0..sound.channels() {
                    region.read_channel(Lane::In, 2 * pair + side, &mut sound.channel_mut(side)[..frames]);
                }
            }
        }
        if let Some(key) = self.wiring.key.and_then(|port| self.rig.input::<Audio>(port)) {
            for channel in 0..key.channels() {
                region.read_channel(Lane::Key, channel, &mut key.channel_mut(channel)[..frames]);
            }
        }
        // A live note to the processor's live port when it has one (a
        // CLAP), else with the track's.
        for (note, live) in region.notes() {
            let port = if live {
                self.wiring.live.or(self.wiring.notes)
            } else {
                self.wiring.notes
            };
            if let Some(notes) = port.and_then(|port| self.rig.input::<Midi>(port)) {
                notes.push(note);
            }
        }
        if let Some(timeline) = self.wiring.timeline.and_then(|port| self.rig.input::<Timeline>(port)) {
            region.runs().for_each(|run| {
                timeline.push(run);
            });
        }
        for value in region.values() {
            self.processor.automate(value.at, value.index, value.value);
        }
        let block = Block::new(header.start, header.frames, SampleRate::constant(header.rate.max(1)));
        self.rig.run(&mut *self.processor, &block);
        // The lane's channels from the main's pairs out in order (a mono
        // first pair on both sides), silence past them.
        for channel in 0..usize::from(region.shape().channels) {
            let out = self
                .mains_out
                .get(channel / 2)
                .and_then(|port| self.rig.output::<Audio>(*port))
                .filter(|out| out.channels() > 0);
            match out {
                Some(out) => self.scratch[..frames].copy_from_slice(&out.channel((channel % 2).min(out.channels() - 1))[..frames]),
                None => self.scratch[..frames].fill(0.0),
            }
            region.write_channel(Lane::Out, channel, &self.scratch[..frames]);
        }
        self.number = posted;
        region.finish(posted);
        true
    }
}

/// Serve blocks until `stop` is set.
pub fn serve(region: &Region, served: &mut Served, stop: &AtomicBool) {
    let mut idle_since = Instant::now();
    let mut looks = 0u32;
    while !stop.load(Ordering::Acquire) {
        if served.run_posted(region) {
            idle_since = Instant::now();
            looks = 0;
            continue;
        }
        looks = looks.saturating_add(1);
        if looks < 2_000 {
            std::hint::spin_loop();
        } else if idle_since.elapsed() < SLEEP_AFTER {
            std::thread::yield_now();
        } else {
            region.sleep_until_posted(served.number, LOOK_AT_STOP);
        }
    }
}
