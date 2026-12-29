//! The child's half of the block exchange: it waits for a block in the
//! [`Region`], runs its plug-in's processor over it, writes the sound back
//! and says it's done.
//!
//! It spins a little after each block, when the next is likeliest, then
//! yields, then sleeps on the region's `posted` once it has been idle a
//! while, woken by the next block's post (`Region::sleep_until_posted`).
//!
//! **On macOS it sleeps straight after its spin, and runs live blocks in
//! real time** ([`Urgency`]). A mix has a thread like this for every plug-in
//! in it, and the engine's real-time threads wait for each in turn. Yielding
//! for 2 ms a block, at an ordinary priority, the 78 plug-ins of an album
//! song took every core of an M1 Max from each other.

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
    urgency::Urgency,
};

/// How often it looks for the next block in a row before it yields.
const LOOKS: u32 = if cfg!(target_os = "macos") { 200 } else { 2_000 };
/// Idle this long and the child sleeps until a block is posted.
const SLEEP_AFTER: Duration = if cfg!(target_os = "macos") {
    Duration::ZERO
} else {
    Duration::from_millis(2)
};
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
    /// How urgent its thread is; `None` leaves the thread as it is.
    urgency: Option<Urgency>,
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
            urgency: None,
        }
    }

    /// Serving live blocks as urgently as the engine waits for them (it's
    /// the calling thread's, which serves from here on).
    #[must_use]
    pub fn hurried(mut self, urgency: Urgency) -> Served {
        self.urgency = Some(urgency);
        self
    }

    /// Run the block the engine posted, if there's a new one: whether there
    /// was.
    pub fn run_posted(&mut self, region: &Region) -> bool {
        let posted = region.posted();
        if posted == self.number {
            return false;
        }
        let header = region.header();
        if let Some(urgency) = &mut self.urgency {
            urgency.begin(&header);
        }
        let granted = region.granted();
        if let Some(frames) = granted.filter(|_| granted != self.granted) {
            self.processor.compensate(frames);
            self.granted = granted;
        }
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
        if let Some(urgency) = &self.urgency {
            urgency.end();
        }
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
        if looks < LOOKS {
            std::hint::spin_loop();
        } else if idle_since.elapsed() < SLEEP_AFTER {
            std::thread::yield_now();
        } else {
            region.sleep_until_posted(served.number, LOOK_AT_STOP);
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use crate::region::{Header, Shape};

    /// The thread's own CPU time so far.
    fn thread_cpu() -> Duration {
        let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: writes the one timespec it's given.
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut now) };
        Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
    }

    /// Between two blocks a plug-in's thread leaves the core to the others:
    /// a mix of 78 had each hold one for 2 ms of every 5.3.
    #[test]
    fn a_child_between_blocks_holds_no_core() {
        const BLOCKS: u32 = 40;
        let folder = std::env::temp_dir().join(format!("plugin-sandbox-idle-{}", std::process::id()));
        let shape = Shape {
            channels: 2,
            max_frames: 256,
        };
        let made = Region::create(&folder, shape).unwrap();
        let opened = Region::open(made.path()).unwrap();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let stopping = std::sync::Arc::clone(&stop);
        let child = std::thread::spawn(move || {
            let mut served = Served::new(Box::new(Through), &opened);
            let before = thread_cpu();
            serve(&opened, &mut served, &stopping);
            thread_cpu() - before
        });
        for number in 1..=BLOCKS {
            made.write_header(&Header {
                frames: 256,
                rate: 48_000,
                start: u64::from(number) * 256,
                live: true,
            });
            made.post(number);
            while made.done() != number {
                made.sleep_while_done_is(number - 1, Duration::from_millis(10));
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        stop.store(true, Ordering::Release);
        let used = child.join().unwrap();
        assert!(
            used < Duration::from_millis(20),
            "{BLOCKS} blocks 3 ms apart used {used:?} of a core"
        );
    }

    /// A processor that does nothing.
    struct Through;

    impl Processor for Through {
        fn name(&self) -> &'static str {
            "through"
        }
        fn ports(&self) -> &[processor::Port] {
            &[]
        }
        fn process(&mut self, _: &Block, _: &processor::Inputs<'_>, _: &mut processor::Outputs<'_>) {}
    }
}
