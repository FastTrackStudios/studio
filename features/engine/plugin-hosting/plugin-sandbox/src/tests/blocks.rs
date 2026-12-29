//! The block exchange with the child played by a thread of this test: the
//! child's sound comes back, a late child leaves blocks dry until it
//! catches up, a dead one leaves every block dry at once, and the engine's
//! side never touches the allocator.

architect::rt::count_allocations!();

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

use crate::{
    Latencies, SandboxedProcessor, Watch,
    region::{Region, Shape},
    serve::{Served, serve},
};
use audio::Audio;
use plugin_host::{AudioPort, Ports};
use processor::{Format, Inputs, Outputs, Port, Processor, Rig};
use time::{Block, SampleRate};

const FRAMES: u32 = 64;
const RATE: u32 = 48_000;

fn effect_ports() -> &'static [Port] {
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

/// Halves its input. Holds each block while `hold` is set, and counts them.
struct Half {
    hold: Arc<AtomicBool>,
    ran: Arc<AtomicU64>,
}

impl Processor for Half {
    fn name(&self) -> &'static str {
        "half"
    }

    fn ports(&self) -> &[Port] {
        effect_ports()
    }

    fn process(&mut self, _: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        while self.hold.load(Ordering::Acquire) {
            std::hint::spin_loop();
        }
        let input = inputs.get::<Audio>(0).expect("sound in");
        let out = outputs.get_mut::<Audio>(0).expect("sound out");
        for (channel, buffer) in out.channels_mut().enumerate() {
            for (sample, from) in buffer.iter_mut().zip(input.channel(channel)) {
                *sample = from * 0.5;
            }
        }
        self.ran.fetch_add(1, Ordering::Release);
    }
}

/// The engine's processor and a child thread serving it.
struct Pair {
    processor: SandboxedProcessor,
    watch: Arc<Watch>,
    hold: Arc<AtomicBool>,
    ran: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    child: Option<thread::JoinHandle<()>>,
}

impl Drop for Pair {
    fn drop(&mut self) {
        self.hold.store(false, Ordering::Release);
        self.stop.store(true, Ordering::Release);
        if let Some(child) = self.child.take() {
            child.join().unwrap();
        }
    }
}

fn region_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("plugin-sandbox-blocks-{}-{name}", std::process::id()))
}

/// A pair whose child thread starts serving if `child` is set.
fn pair(name: &str, deadline: Duration, child: bool) -> Pair {
    let region = Region::create(
        &region_path(name),
        Shape {
            channels: 2,
            max_frames: FRAMES,
        },
    )
    .unwrap();
    let (hold, ran, stop) = (Arc::default(), Arc::<AtomicU64>::default(), Arc::<AtomicBool>::default());
    let child = child.then(|| {
        let opened = Region::open(region.path()).unwrap();
        let half = Half {
            hold: Arc::clone(&hold),
            ran: Arc::clone(&ran),
        };
        let stop = Arc::clone(&stop);
        thread::spawn(move || {
            let mut served = Served::new(Box::new(half), &opened);
            serve(&opened, &mut served, &stop);
        })
    });
    let watch = Arc::new(Watch::default());
    Pair {
        processor: SandboxedProcessor::new(region, effect_ports(), Latencies { now: 0, most: 0 }, deadline, Arc::clone(&watch)),
        watch,
        hold,
        ran,
        stop,
        child,
    }
}

fn format() -> Format {
    Format {
        max_frames: FRAMES,
        channels: 2,
        events: 16,
    }
}

/// One block of `level` in; the left channel's first sample out.
fn block(rig: &mut Rig, processor: &mut SandboxedProcessor, n: u64, level: f32) -> f32 {
    rig.clear_inputs(FRAMES);
    let input = rig.input::<Audio>(0).unwrap();
    input.channel_mut(0).fill(level);
    input.channel_mut(1).fill(level);
    rig.run(processor, &Block::new(n * u64::from(FRAMES), FRAMES, SampleRate::constant(RATE)));
    rig.output::<Audio>(0).unwrap().channel(0)[0]
}

/// Blocks of `level` from `n` on until one comes back other than dry: what
/// came, and the block after it. A dry block doesn't wait, so thousands can
/// pass before the child's thread gets a processor: they're given time, not
/// a number of tries.
fn until_served(rig: &mut Rig, processor: &mut SandboxedProcessor, mut n: u64, level: f32) -> (f32, u64) {
    let started = std::time::Instant::now();
    loop {
        let out = block(rig, processor, n, level);
        n += 1;
        if out != level || started.elapsed() > Duration::from_secs(5) {
            return (out, n);
        }
        std::thread::yield_now();
    }
}

/// A deadline no healthy test machine misses.
const GENEROUS: Duration = Duration::from_secs(2);

#[test]
fn the_child_s_sound_comes_back_in_the_same_block() {
    let mut pair = pair("sound", GENEROUS, true);
    let mut rig = Rig::new(&pair.processor, &format());
    for n in 0..100 {
        assert_eq!(block(&mut rig, &mut pair.processor, n, 0.8), 0.4, "block {n}");
    }
    assert_eq!(pair.watch.late(), 0);
}

#[test]
fn a_late_child_leaves_blocks_dry_and_gets_no_new_one_until_it_catches_up() {
    let mut pair = pair("late", Duration::from_millis(1), true);
    let mut rig = Rig::new(&pair.processor, &format());
    // A thread can take longer than the deadline to start: blocks until
    // the child is serving.
    let (out, n) = until_served(&mut rig, &mut pair.processor, 0, 0.8);
    assert_eq!(out, 0.4, "the child never served");
    let ran = pair.ran.load(Ordering::Acquire);
    let late = pair.watch.late();
    // The child holds its next block past the deadline: dry.
    pair.hold.store(true, Ordering::Release);
    assert_eq!(block(&mut rig, &mut pair.processor, n, 0.8), 0.8, "late: dry");
    // Still busy with it: dry again, and nothing new handed over.
    assert_eq!(block(&mut rig, &mut pair.processor, n + 1, 0.6), 0.6);
    assert_eq!(block(&mut rig, &mut pair.processor, n + 2, 0.6), 0.6);
    assert_eq!(pair.ran.load(Ordering::Acquire), ran, "the held block hasn't finished");
    // It catches up: the next blocks are its own again.
    pair.hold.store(false, Ordering::Release);
    while pair.ran.load(Ordering::Acquire) < ran + 1 {
        std::hint::spin_loop();
    }
    let (out, _) = until_served(&mut rig, &mut pair.processor, n + 3, 0.6);
    assert_eq!(out, 0.3, "processed again once caught up");
    assert!(pair.watch.late() >= late + 3, "every dry block counted: {}", pair.watch.late());
}

#[test]
fn a_dead_child_leaves_its_slot_passing_dry_at_once() {
    // No child at all, and a deadline that would show if it were waited.
    let mut pair = pair("dead", Duration::from_secs(60), false);
    pair.watch.die();
    let mut rig = Rig::new(&pair.processor, &format());
    let started = std::time::Instant::now();
    for n in 0..10 {
        assert_eq!(block(&mut rig, &mut pair.processor, n, 0.7), 0.7);
    }
    assert!(started.elapsed() < Duration::from_secs(1), "no block waited");
}

#[test]
fn a_child_that_never_answers_costs_one_deadline_then_passes_dry() {
    let mut pair = pair("silent", Duration::from_millis(2), false);
    let mut rig = Rig::new(&pair.processor, &format());
    for n in 0..20 {
        assert_eq!(block(&mut rig, &mut pair.processor, n, 0.25), 0.25);
    }
    assert_eq!(pair.watch.late(), 20);
}

#[test]
fn the_engine_s_side_never_allocates_served_late_or_dead() {
    let mut pair = pair("no-alloc", Duration::from_millis(1), true);
    let mut rig = Rig::new(&pair.processor, &format());
    block(&mut rig, &mut pair.processor, 0, 0.5);
    let hold = Arc::clone(&pair.hold);
    architect::rt::assert_no_alloc(|| {
        for n in 1..2_000u64 {
            // Late now and then, so the dry and catch-up paths run too.
            hold.store(n % 500 == 0, Ordering::Release);
            pair.processor.automate(n * u64::from(FRAMES), 0, 0.5);
            block(&mut rig, &mut pair.processor, n, 0.5);
        }
        hold.store(false, Ordering::Release);
        pair.watch.die();
        for n in 2_000..2_100u64 {
            block(&mut rig, &mut pair.processor, n, 0.5);
        }
    });
}
