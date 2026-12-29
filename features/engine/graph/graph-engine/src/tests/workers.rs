//! The graph on several threads (`graph_with_workers`): what one thread
//! renders, bit for bit, whatever the workers; each processor run by one
//! thread at a time; nothing allocated on the real-time thread.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use crate::{GraphProcessor, graph_with_workers};
use audio::Audio;
use graph::NodeId;
use processor::{Format, Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

// The counting allocator is installed once for the crate's tests, in `src/tests.rs`.
const FRAMES: u32 = 128;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};
const RATE: SampleRate = SampleRate::constant(48_000);
const SOURCES: usize = 12;
const BUSES: usize = 3;

/// Noise of its own seed, on the song's frames.
struct Source(u64);

impl Processor for Source {
    fn name(&self) -> &'static str {
        "source"
    }
    fn ports(&self) -> &[Port] {
        const PORTS: &[Port] = &[Port::output::<Audio>("out")];
        PORTS
    }
    fn process(&mut self, block: &Block, _: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let Some(out) = outputs.get_mut::<Audio>(0) else { return };
        for channel in 0..2 {
            for (k, sample) in out.channel_mut(channel)[..block.frames as usize].iter_mut().enumerate() {
                let n = (block.start + k as u64)
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(self.0 * 1_442_695_040_888_963_407 + channel as u64);
                *sample = ((n >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 0.3;
            }
        }
    }
}

/// A one-pole filter with a state of its own (so the order its samples are
/// added in shows), that says if a second thread ever enters it while one
/// is in it (`entered`), and counts its runs (`runs`).
struct Filter {
    state: [f32; 2],
    /// Computed for at least this long a block (busy, not asleep).
    busy_for: std::time::Duration,
    busy: AtomicBool,
    entered: Arc<AtomicU64>,
    runs: Arc<AtomicU64>,
}

impl Processor for Filter {
    fn name(&self) -> &'static str {
        "filter"
    }
    fn ports(&self) -> &[Port] {
        const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
        PORTS
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.busy.swap(true, Ordering::AcqRel) {
            self.entered.fetch_add(1, Ordering::Relaxed);
        }
        self.runs.fetch_add(1, Ordering::Relaxed);
        let began = std::time::Instant::now();
        while began.elapsed() < self.busy_for {
            std::hint::spin_loop();
        }
        if let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) {
            for channel in 0..2 {
                for k in 0..block.frames as usize {
                    self.state[channel] = 0.8f32.mul_add(self.state[channel], 0.37 * input.channel(channel)[k]);
                    out.channel_mut(channel)[k] = self.state[channel];
                }
            }
        }
        self.busy.store(false, Ordering::Release);
    }
}

struct Song {
    player: GraphProcessor,
    master: NodeId,
    entered: Arc<AtomicU64>,
    runs: Arc<AtomicU64>,
    graph: crate::GraphController,
}

/// Sources, each through a filter into one of three buses (filters too),
/// the buses into the master: four depths, twelve side by side.
fn song(workers: usize) -> Song {
    song_busy(workers, std::time::Duration::ZERO)
}

/// [`song`], every filter computing for `busy_for` a block.
fn song_busy(workers: usize, busy_for: std::time::Duration) -> Song {
    let (mut graph, player) = graph_with_workers(FORMAT, 64, workers);
    let (entered, runs) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let filter = |graph: &mut crate::GraphController| {
        graph
            .add(Filter {
                state: [0.0; 2],
                busy_for,
                busy: AtomicBool::new(false),
                entered: entered.clone(),
                runs: runs.clone(),
            })
            .unwrap()
    };
    let buses: Vec<NodeId> = (0..BUSES).map(|_| filter(&mut graph)).collect();
    let master = graph.add_outlet::<Audio>().unwrap();
    for bus in &buses {
        graph.connect(*bus, "out", master, "in").unwrap();
    }
    for n in 0..SOURCES {
        let source = graph.add(Source(n as u64)).unwrap();
        let track = filter(&mut graph);
        graph.connect(source, "out", track, "in").unwrap();
        graph.connect(track, "out", buses[n % BUSES], "in").unwrap();
    }
    graph.commit().unwrap();
    Song {
        player,
        master,
        entered,
        runs,
        graph,
    }
}

/// `blocks` blocks of the master, both channels.
fn render(song: &mut Song, blocks: usize) -> Vec<f32> {
    let mut heard = Vec::with_capacity(blocks * 2 * FRAMES as usize);
    let mut block = Block::new(0, FRAMES, RATE);
    for _ in 0..blocks {
        song.player.process(&block).unwrap();
        let out = song.player.output::<Audio>(song.master, 0).unwrap();
        for channel in 0..2 {
            heard.extend_from_slice(&out.channel(channel)[..FRAMES as usize]);
        }
        block = block.next();
    }
    heard
}

#[test]
fn a_render_on_any_number_of_workers_is_the_render_on_one_thread_bit_for_bit() {
    let one = render(&mut song(0), 200);
    assert!(one.iter().any(|s| s.abs() > 0.01), "the song is heard");
    for workers in [1, 2, 3, 7] {
        let mut on = song(workers);
        assert_eq!(on.player.workers(), workers);
        let many = render(&mut on, 200);
        let first = one.iter().zip(&many).position(|(a, b)| a.to_bits() != b.to_bits());
        assert_eq!(first, None, "{workers} workers differ from one thread");
    }
}

#[test]
fn short_device_blocks_run_once_in_order_without_allocating() {
    let mut one = song(0);
    let mut many = song(7);
    many.graph.set_event_block_frames(32);
    many.graph.commit().unwrap();
    let mut block = Block::new(0, 32, RATE);
    for _ in 0..200 {
        one.player.process(&block).unwrap();
        architect::rt::assert_no_alloc(|| many.player.process(&block).unwrap());
        let a = one.player.output::<Audio>(one.master, 0).unwrap();
        let b = many.player.output::<Audio>(many.master, 0).unwrap();
        for channel in 0..2 {
            for (x, y) in a.channel(channel).iter().zip(b.channel(channel)).take(32) {
                assert_eq!(x.to_bits(), y.to_bits());
            }
        }
        block = block.next();
    }
    assert_eq!(one.runs.load(Ordering::Relaxed), many.runs.load(Ordering::Relaxed));
}

/// Old `cells_hand_out_one_index_each` (the scheduler's cells, each index
/// reached by one thread at a time): every processor is run once a block,
/// and never by two threads at once.
#[test]
fn each_processor_runs_once_a_block_on_one_thread_at_a_time() {
    let mut on = song(7);
    render(&mut on, 500);
    assert_eq!(on.runs.load(Ordering::Relaxed), 500 * (SOURCES + BUSES) as u64);
    assert_eq!(
        on.entered.load(Ordering::Relaxed),
        0,
        "a processor was entered by a second thread while one was in it"
    );
}

/// The real-time thread hands out a block's depths, waits for them and
/// reads what they wrote with no allocation (the workers are made with the
/// graph, on the control side).
#[test]
fn the_real_time_thread_allocates_nothing_with_workers() {
    let mut on = song(3);
    let mut block = Block::new(0, FRAMES, RATE);
    on.player.process(&block).unwrap();
    block = block.next();
    architect::rt::assert_no_alloc(|| {
        for _ in 0..200 {
            on.player.process(&block).unwrap();
            block = block.next();
        }
    });
}

/// Asked for real-time priority for the device's block, every worker takes
/// it from its own thread and says what it got: on macOS the
/// time-constraint policy, always permitted; elsewhere real-time or why not.
#[test]
fn every_worker_takes_the_priority_asked_and_says_what_it_got() {
    let on = song(3);
    let workers = on.graph.workers();
    assert_eq!(workers.reading().granted, vec![None; 3], "none asked yet");
    workers.set_priority(Some(crate::WorkerPriority {
        period: std::time::Duration::from_micros(2_667),
        workgroup: None,
    }));
    assert!(workers.settled(std::time::Duration::from_secs(5)), "every worker answered");
    let granted = workers.reading().granted;
    assert_eq!(granted.len(), 3);
    for got in granted.into_iter().map(Option::unwrap) {
        #[cfg(target_os = "macos")]
        assert_eq!(got, realtime_thread::Granted::TimeConstraint);
        #[cfg(not(target_os = "macos"))]
        assert!(
            got.is_realtime() || matches!(&got, realtime_thread::Granted::Normal(why) if !why.is_empty()),
            "{got}"
        );
    }
}

/// The blocks in which the real-time thread waited for a worker are
/// counted, with the longest wait, which starts again at each reading; with
/// no workers it never waits.
#[test]
fn the_real_time_thread_s_waits_on_workers_are_counted() {
    let busy = std::time::Duration::from_micros(20);
    let mut alone = song_busy(0, busy);
    render(&mut alone, 50);
    assert_eq!(alone.graph.workers().reading(), crate::WorkerReading::default());
    let mut on = song_busy(3, busy);
    render(&mut on, 50);
    let first = on.graph.workers().reading();
    assert!(first.waits > 0 && first.waits <= 50, "{first:?}");
    assert!(first.longest_wait_ns > 0, "{first:?}");
    let again = on.graph.workers().reading();
    assert_eq!((again.waits, again.longest_wait_ns), (first.waits, 0), "the longest starts again");
}

#[test]
fn export_runs_each_processor_once_and_sums_in_connection_order() {
    let expected = render(&mut song(0), 200);
    for workers in [0, 1, 3, 7, 12] {
        let mut print = song(workers);
        print.graph.for_export();
        print.graph.commit().unwrap();
        let out = render(&mut print, 200);
        assert!(
            out.iter().zip(&expected).all(|(a, b)| a.to_bits() == b.to_bits()),
            "{workers} workers"
        );
        assert_eq!(print.runs.load(Ordering::Relaxed), 200 * (SOURCES + BUSES) as u64);
        assert_eq!(print.entered.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn sound_standstill_watch_leaves_parallel_audio_bit_exact_without_allocating() {
    let mut watched = song(3);
    let clock = watched.player.watch_sound();
    let mut plain = song(3);
    let mut block = Block::new(0, FRAMES, RATE);
    for _ in 0..100 {
        plain.player.process(&block).unwrap();
        architect::rt::assert_no_alloc(|| {
            clock.enter();
            watched.player.process(&block).unwrap();
            clock.finish();
        });
        for channel in 0..2 {
            let samples = |s: &Song| {
                s.player
                    .output::<Audio>(s.master, 0)
                    .unwrap()
                    .channel(channel)
                    .iter()
                    .map(|x| x.to_bits())
                    .collect::<Vec<_>>()
            };
            assert_eq!(samples(&plain), samples(&watched));
        }
        assert!(clock.claims().is_empty());
        block = block.next();
    }
    assert_eq!(clock.progress().0, 100);
}
