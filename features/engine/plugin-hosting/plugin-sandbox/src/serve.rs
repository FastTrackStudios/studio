//! The child's half of the block exchange: it waits for a block in the
//! [`Region`], runs its plug-in's processor over it, writes the sound back
//! and says it's done.
//!
//! The child can wait as it likes (it's not the engine's audio thread): it
//! spins a little after each block, when the next is likeliest, then
//! yields, then sleeps in short naps once it has been idle a while.

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use audio::Audio;
use midi::Midi;
use processor::{Events, Format, Processor, Rig};
use time::{Block, SampleRate};
use transport::{Timeline, TimelineEvent};

use crate::{
    region::{NOTES, Region},
    sandboxed::Wiring,
};

/// Idle this long and the child naps between looks.
const NAP_AFTER: Duration = Duration::from_millis(2);
const NAP: Duration = Duration::from_micros(100);

/// A processor served from a region: its buffers, made once.
pub struct Served {
    processor: Box<dyn Processor>,
    rig: Rig,
    wiring: Wiring,
    /// The last block run.
    number: u32,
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
            processor,
            number: region.done(),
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
        let header = region.header();
        let frames = header.frames as usize;
        self.rig.clear_inputs(header.frames);
        if let Some(sound) = self.wiring.sound.and_then(|port| self.rig.input::<Audio>(port)) {
            for channel in 0..sound.channels() {
                region.read_channel(false, channel, &mut sound.channel_mut(channel)[..frames]);
            }
        }
        if let Some(notes) = self.wiring.notes.and_then(|port| self.rig.input::<Midi>(port)) {
            region.notes().for_each(|note| {
                notes.push(note);
            });
        }
        if let Some(timeline) = self.wiring.timeline.and_then(|port| self.rig.input::<Timeline>(port)) {
            push_position(timeline, &header);
        }
        for value in region.values() {
            self.processor.automate(value.at, value.index, value.value);
        }
        let block = Block::new(header.start, header.frames, SampleRate::constant(header.rate.max(1)));
        self.rig.run(&mut *self.processor, &block);
        if let Some(out) = self.rig.output::<Audio>(0) {
            for channel in 0..usize::from(region.shape().channels) {
                let from = out.channel(channel.min(out.channels().saturating_sub(1)));
                self.scratch[..frames].copy_from_slice(&from[..frames]);
                region.write_channel(true, channel, &self.scratch[..frames]);
            }
        }
        self.number = posted;
        region.finish(posted);
        true
    }
}

/// Where the song is, as the one timeline event of the block.
fn push_position(timeline: &mut Events<TimelineEvent>, header: &crate::region::Header) {
    timeline.push(TimelineEvent {
        offset: 0,
        position: time::Samples(header.position),
        playing: header.playing,
        bpm: header.tempo,
        metronome: false,
        rate: 1.0,
        fraction: 0.0,
    });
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
        } else if idle_since.elapsed() < NAP_AFTER {
            std::thread::yield_now();
        } else {
            std::thread::sleep(NAP);
        }
    }
}
