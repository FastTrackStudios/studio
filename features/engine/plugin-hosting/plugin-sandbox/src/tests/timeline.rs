//! A sandboxed plug-in hears the song's timeline as the engine follows it:
//! every run of a block (a loop wrap mid-block makes two), and the right
//! position after blocks it missed.

use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use crate::{
    Latencies, SandboxedProcessor, Watch,
    region::{Region, Shape},
    serve::{Served, serve},
};
use plugin_host::{AudioPort, Ports};
use processor::{Format, Inputs, Outputs, Port, Processor, Rig};
use time::{Block, SampleRate, Samples};
use transport::{Follow, Timeline, TimelineEvent};

const FRAMES: u32 = 64;

fn ports() -> &'static [Port] {
    let main = AudioPort {
        name: "main".into(),
        channels: 2,
        main: true,
    };
    plugin_audio::ports_for(&Ports {
        audio_in: vec![main.clone()],
        audio_out: vec![main],
        ..Ports::default()
    })
}

/// Records each run of every block: (block start, run offset, position).
struct Listener {
    heard: Arc<Mutex<Vec<(u64, u32, i64)>>>,
    follow: Follow,
    hold: Arc<AtomicBool>,
}

impl Processor for Listener {
    fn name(&self) -> &'static str {
        "listener"
    }

    fn ports(&self) -> &[Port] {
        ports()
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, _: &mut Outputs<'_>) {
        while self.hold.load(Ordering::Acquire) {
            std::hint::spin_loop();
        }
        let timeline = inputs.get::<Timeline>(1).expect("the timeline");
        let mut heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        self.follow
            .block(timeline, block.frames, |run| heard.push((block.start, run.offset, run.position.0)));
    }
}

fn event(offset: u32, position: i64) -> TimelineEvent {
    TimelineEvent {
        offset,
        position: Samples(position),
        playing: true,
        bpm: 120.0,
        quarters_past: 0.0,
        metronome: false,
        rate: 1.0,
        fraction: 0.0,
        looping: Default::default(),
        meter: Default::default(),
    }
}

#[test]
fn every_run_crosses_and_a_missed_block_is_a_jump_to_where_the_song_is() {
    let path = std::env::temp_dir().join(format!("plugin-sandbox-timeline-{}", std::process::id()));
    let region = Region::create(
        &path,
        Shape {
            channels: 2,
            max_frames: FRAMES,
        },
    )
    .unwrap();
    let opened = Region::open(&path).unwrap();
    let (heard, hold, stop) = (
        Arc::<Mutex<Vec<_>>>::default(),
        Arc::<AtomicBool>::default(),
        Arc::<AtomicBool>::default(),
    );
    let child = {
        let listener = Listener {
            heard: Arc::clone(&heard),
            follow: Follow::default(),
            hold: Arc::clone(&hold),
        };
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut served = Served::new(Box::new(listener), &opened);
            serve(&opened, &mut served, &stop);
        })
    };
    let mut sandboxed = SandboxedProcessor::new(
        region,
        ports(),
        Latencies { now: 0, most: 0 },
        Duration::from_millis(500),
        Arc::new(Watch::default()),
    );
    let mut rig = Rig::new(
        &sandboxed,
        &Format {
            max_frames: FRAMES,
            channels: 2,
            events: 16,
        },
    );
    let mut run = |rig: &mut Rig, n: u64, events: &[TimelineEvent]| {
        rig.clear_inputs(FRAMES);
        for event in events {
            rig.input::<Timeline>(1).unwrap().push(*event);
        }
        rig.run(
            &mut sandboxed,
            &Block::new(n * u64::from(FRAMES), FRAMES, SampleRate::constant(48_000)),
        );
    };
    // Block 0 plays from 9,000 and wraps to 1,000 on frame 32.
    run(&mut rig, 0, &[event(0, 9_000), event(32, 1_000)]);
    // Block 1 carries on with no event: 1,032 on.
    run(&mut rig, 1, &[]);
    // The child holds block 2: it's late, block 3 isn't handed over.
    hold.store(true, Ordering::Release);
    run(&mut rig, 2, &[]);
    run(&mut rig, 3, &[]);
    hold.store(false, Ordering::Release);
    while heard.lock().unwrap().len() < 4 {
        std::hint::spin_loop();
    }
    // Once caught up, the child hears a block at the song's place. Those
    // before it are dry and don't wait: they're given time, not a number of
    // tries.
    let started = std::time::Instant::now();
    let caught_up = || heard.lock().unwrap().iter().any(|(start, ..)| *start >= 4 * u64::from(FRAMES));
    let mut n = 4;
    while !caught_up() && started.elapsed() < Duration::from_secs(5) {
        run(&mut rig, n, &[]);
        n += 1;
        std::thread::yield_now();
    }
    assert!(caught_up(), "the child never caught up");
    stop.store(true, Ordering::Release);
    child.join().unwrap();
    let heard = heard.lock().unwrap().clone();
    assert_eq!(&heard[..2], &[(0, 0, 9_000), (0, 32, 1_000)], "the wrap is a run of its own");
    assert_eq!(heard[2], (64, 0, 1_032), "a block with no event carries on");
    assert_eq!(heard[3], (128, 0, 1_096), "the held block, once it ran");
    let (start, offset, position) = heard[4];
    assert_eq!(offset, 0);
    assert_eq!(
        position,
        1_032 + (start as i64 - 64),
        "after missing blocks, it hears where the song is: a jump, as a locate"
    );
    let _ = std::fs::remove_file(path);
}
