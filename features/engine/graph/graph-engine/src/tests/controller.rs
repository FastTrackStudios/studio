//! What the controller refuses, and when: every refusal is a value, found on
//! the control side, and leaves the graph as it was.

use crate::{CHANGES_IN_FLIGHT, graph};
use audio::Audio;
use dmx::Dmx;
use graph::GraphError;
use processor::{ConnectError, Direction, Format, Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};
use video::Video;

const FORMAT: Format = Format {
    max_frames: 64,
    channels: 1,
    events: 8,
};
const BLOCK: Block = Block::new(0, 64, SampleRate::constant(48_000));

/// A processor that does nothing, with whatever ports it's given.
struct Stub(&'static [Port]);

impl Processor for Stub {
    fn name(&self) -> &'static str {
        "stub"
    }
    fn ports(&self) -> &[Port] {
        self.0
    }
    fn process(&mut self, _: &Block, _: &Inputs<'_>, _: &mut Outputs<'_>) {}
}

const AUDIO: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
const LIGHTS: &[Port] = &[Port::input::<Dmx>("in"), Port::output::<Dmx>("out")];
const PICTURES: &[Port] = &[Port::input::<Video>("in"), Port::output::<Video>("out")];

#[test]
fn audio_into_a_dmx_port_is_refused_when_the_graph_is_built() {
    let (mut graph, _) = graph(FORMAT, 8);
    let (sound, lights) = (graph.add(Stub(AUDIO)).unwrap(), graph.add(Stub(LIGHTS)).unwrap());
    assert_eq!(
        graph.connect(sound, "out", lights, "in"),
        Err(GraphError::Connect(ConnectError::KindMismatch { from: "audio", to: "dmx" }))
    );
    assert_eq!(
        graph.disconnect(sound, "out", lights, "in"),
        Err(GraphError::Connect(ConnectError::KindMismatch { from: "audio", to: "dmx" }))
    );
}

#[test]
fn a_second_video_source_into_one_input_is_refused() {
    let (mut graph, _) = graph(FORMAT, 8);
    let [camera, titles, screen] = [(); 3].map(|_| graph.add(Stub(PICTURES)).unwrap());
    graph.connect(camera, "out", screen, "in").unwrap();
    assert_eq!(
        graph.connect(titles, "out", screen, "in"),
        Err(GraphError::FanIn { media: "video" })
    );
}

#[test]
fn audio_and_dmx_take_several_sources() {
    let (mut graph, _) = graph(FORMAT, 8);
    let [a, b, mix] = [(); 3].map(|_| graph.add(Stub(AUDIO)).unwrap());
    graph.connect(a, "out", mix, "in").unwrap();
    graph.connect(b, "out", mix, "in").unwrap();
    let [c, d, desk] = [(); 3].map(|_| graph.add(Stub(LIGHTS)).unwrap());
    graph.connect(c, "out", desk, "in").unwrap();
    graph.connect(d, "out", desk, "in").unwrap();
}

#[test]
fn a_loop_is_refused() {
    let (mut graph, _) = graph(FORMAT, 8);
    let [a, b, c] = [(); 3].map(|_| graph.add(Stub(AUDIO)).unwrap());
    graph.connect(a, "out", b, "in").unwrap();
    graph.connect(b, "out", c, "in").unwrap();
    assert_eq!(graph.connect(c, "out", a, "in"), Err(GraphError::Loop));
    assert_eq!(
        graph.connect(a, "out", a, "in"),
        Err(GraphError::Loop),
        "a processor into itself is a loop"
    );
}

#[test]
fn unknown_ports_nodes_and_repeats_are_refused() {
    let (mut graph, _) = graph(FORMAT, 8);
    let [a, b] = [(); 2].map(|_| graph.add(Stub(AUDIO)).unwrap());
    assert_eq!(
        graph.connect(a, "sidechain", b, "in"),
        Err(GraphError::UnknownPort {
            node: a,
            port: "sidechain".into(),
            direction: Direction::Output
        })
    );
    assert_eq!(
        graph.connect(a, "in", b, "in"),
        Err(GraphError::UnknownPort {
            node: a,
            port: "in".into(),
            direction: Direction::Output
        }),
        "`in` is not an output"
    );
    graph.connect(a, "out", b, "in").unwrap();
    assert_eq!(graph.connect(a, "out", b, "in"), Err(GraphError::AlreadyConnected));
    graph.remove(b).unwrap();
    assert_eq!(graph.connect(a, "out", b, "in"), Err(GraphError::UnknownNode(b)));
    assert_eq!(graph.disconnect(a, "out", a, "in"), Err(GraphError::NotConnected));
}

/// Counts its blocks: whether it still runs, and with its own state.
struct Counting(std::sync::Arc<std::sync::atomic::AtomicU32>);

impl Processor for Counting {
    fn name(&self) -> &'static str {
        "counting"
    }
    fn ports(&self) -> &[Port] {
        &[]
    }
    fn process(&mut self, _: &Block, _: &Inputs<'_>, _: &mut Outputs<'_>) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// A graph made for 2 holds as many as it's given: past its room it grows,
/// on the control side, and the real-time side moves every processor into
/// the larger table at a commit; the ones already running run on, their
/// state kept (no processor is made again).
#[test]
fn a_graph_grows_past_its_first_room_and_everything_runs_on() {
    use std::sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    };
    let (mut graph, mut processor) = graph(FORMAT, 2);
    let counts: Vec<Arc<AtomicU32>> = (0..200).map(|_| Arc::new(AtomicU32::new(0))).collect();
    let block = Block::new(0, FORMAT.max_frames, time::SampleRate::constant(48_000));
    for (n, count) in counts.iter().enumerate() {
        graph.add(Counting(count.clone())).unwrap();
        // Commits along the way: some growths land while it plays.
        if n % 37 == 0 {
            graph.commit().unwrap();
            processor.process(&block).unwrap();
        }
    }
    graph.commit().unwrap();
    processor.process(&block).unwrap();
    assert!(graph.capacity() >= 200, "room for every one: {}", graph.capacity());
    assert!(counts.iter().all(|c| c.load(Ordering::Relaxed) >= 1), "every processor runs");
    assert_eq!(
        counts[0].load(Ordering::Relaxed),
        7,
        "the first ran in every block since it was added: the same instance"
    );
}

#[test]
fn changes_wait_for_the_real_time_side_and_their_memory_comes_back() {
    let (mut graph, mut processor) = graph(FORMAT, 8);
    for _ in 0..CHANGES_IN_FLIGHT {
        graph.commit().unwrap();
    }
    assert_eq!(
        graph.commit(),
        Err(GraphError::Busy {
            pending: CHANGES_IN_FLIGHT
        }),
        "the real-time side hasn't run"
    );
    processor.process(&BLOCK).unwrap();
    assert_eq!(processor.changes_applied(), CHANGES_IN_FLIGHT as u64);
    assert_eq!(graph.collect(), CHANGES_IN_FLIGHT, "every change came back to be freed here");
    graph.commit().unwrap();
}

#[test]
fn a_removed_processor_s_id_never_names_another() {
    let (mut graph, mut processor) = graph(FORMAT, 1);
    let first = graph.add(Stub(AUDIO)).unwrap();
    graph.commit().unwrap();
    processor.process(&BLOCK).unwrap();
    graph.remove(first).unwrap();
    graph.commit().unwrap();
    let second = graph.add(Stub(AUDIO)).unwrap();
    graph.commit().unwrap();
    processor.process(&BLOCK).unwrap();
    assert_ne!(first, second, "same slot, new id");
    assert!(processor.output::<Audio>(first, 0).is_none());
    assert!(processor.output::<Audio>(second, 0).is_some());
    assert_eq!(graph.remove(first), Err(GraphError::UnknownNode(first)));
}

#[test]
fn a_block_longer_than_the_graph_was_made_for_is_refused() {
    let (_, mut processor) = graph(FORMAT, 1);
    assert_eq!(
        processor
            .process(&Block::new(0, 65, SampleRate::constant(48_000)))
            .map_err(|e| (e.frames, e.max)),
        Err((65, 64))
    );
}

#[test]
fn a_refused_change_leaves_the_graph_as_it_was() {
    let (mut graph, mut processor) = graph(FORMAT, 4);
    let (sound, lights) = (graph.add(Stub(AUDIO)).unwrap(), graph.add(Stub(LIGHTS)).unwrap());
    let outlet = graph.add_outlet::<Audio>().unwrap();
    graph.connect(sound, "out", outlet, "in").unwrap();
    assert!(graph.connect(sound, "out", lights, "in").is_err());
    graph.commit().unwrap();
    processor.process(&BLOCK).unwrap();
    assert_eq!(graph.meters().len(), 2 + 3, "the graph, three processors, the lateness");
}

/// A parked processor (a setlist song's player made ready, not yet heard)
/// isn't run, nor anything connected through it, until it's unparked: then
/// it runs on as the same instance, with its own state. Parking an unknown
/// node is refused.
#[test]
fn a_parked_processor_is_not_run_until_it_is_unparked() {
    use std::sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    };
    let (mut graph, mut processor) = graph(FORMAT, 4);
    let (kept, parked) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    graph.add(Counting(kept.clone())).unwrap();
    let id = graph.add(Counting(parked.clone())).unwrap();
    graph.commit().unwrap();
    processor.process(&BLOCK).unwrap();
    assert_eq!(parked.load(Ordering::Relaxed), 1);
    graph.park(id, true).unwrap();
    assert!(graph.is_parked(id));
    graph.commit().unwrap();
    for _ in 0..5 {
        processor.process(&BLOCK).unwrap();
    }
    assert_eq!(parked.load(Ordering::Relaxed), 1, "parked: not run");
    assert_eq!(kept.load(Ordering::Relaxed), 6, "the rest run on");
    graph.park(id, false).unwrap();
    graph.commit().unwrap();
    processor.process(&BLOCK).unwrap();
    assert_eq!(parked.load(Ordering::Relaxed), 2, "unparked: the same instance runs on");
    let gone = graph.add(Counting(Arc::new(AtomicU32::new(0)))).unwrap();
    graph.remove(gone).unwrap();
    assert_eq!(graph.park(gone, true), Err(GraphError::UnknownNode(gone)));
}

/// A held commit is with the real-time side but not taken until released,
/// then on the first block starting at or after the frame it was released
/// at (one starting earlier, even holding that frame, doesn't take it); a
/// commit after it waits behind it.
#[test]
fn a_held_commit_is_taken_on_the_first_block_from_its_frame() {
    use std::sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    };
    let (mut graph, mut processor) = graph(FORMAT, 4);
    let rate = SampleRate::constant(48_000);
    let block = |start: u64| Block::new(start, 64, rate);
    let (held, after) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    graph.add(Counting(held.clone())).unwrap();
    graph.commit_held().unwrap();
    assert!(graph.is_holding());
    graph.add(Counting(after.clone())).unwrap();
    graph.commit().unwrap();
    processor.process(&block(0)).unwrap();
    assert_eq!(
        (held.load(Ordering::Relaxed), after.load(Ordering::Relaxed)),
        (0, 0),
        "held, and the commit behind it waits"
    );
    graph.release_at(100);
    assert!(!graph.is_holding());
    processor.process(&block(64)).unwrap();
    assert_eq!(
        held.load(Ordering::Relaxed),
        0,
        "the block from 64 holds frame 100 but starts before it"
    );
    processor.process(&block(128)).unwrap();
    assert_eq!(
        (held.load(Ordering::Relaxed), after.load(Ordering::Relaxed)),
        (1, 1),
        "the first block from 100: both taken"
    );
    assert_eq!(graph.collect(), 2, "their memory came back");

    // Another held over one nobody released: that one is let through.
    let (first, second) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    graph.add(Counting(first.clone())).unwrap();
    graph.commit_held().unwrap();
    graph.add(Counting(second.clone())).unwrap();
    graph.commit_held().unwrap();
    processor.process(&block(192)).unwrap();
    assert_eq!((first.load(Ordering::Relaxed), second.load(Ordering::Relaxed)), (1, 0));
    // Released for later, then wanted sooner.
    graph.release_at(48_000);
    graph.release_sooner(256);
    graph.release_sooner(9_000);
    processor.process(&block(256)).unwrap();
    assert_eq!(second.load(Ordering::Relaxed), 1);
    // One released for later, another after it for sooner: both sooner.
    let (first, second) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    for (taken, frame) in [(&first, 48_000), (&second, 320)] {
        graph.add(Counting(taken.clone())).unwrap();
        graph.commit_held().unwrap();
        graph.release_at(frame);
    }
    processor.process(&block(320)).unwrap();
    assert_eq!((first.load(Ordering::Relaxed), second.load(Ordering::Relaxed)), (1, 1));
}

#[test]
fn stereo_device_has_no_extra_outlet_or_sample_pass() {
    let (mut graph, mut player) = graph(
        Format {
            channels: 2,
            max_frames: 256,
            ..FORMAT
        },
        4,
    );
    let main = graph.add_outlet::<Audio>().unwrap();
    graph.commit().unwrap();
    let mut out = audio::AudioBuffer::new(2, 256);
    for frames in [128, 256] {
        let block = Block::new(0, frames, BLOCK.rate);
        player.process_into::<Audio>(&block, main, &mut out).unwrap();
        // SAFETY: the test owns the processor and runs no workers.
        let schedule = unsafe { &*player.core.schedule.get() };
        assert!(schedule.hardware.is_empty());
        assert_eq!(schedule.steps.len(), 1);
        let mut timings = [Vec::new(), Vec::new()];
        for i in 0..22 {
            let start = std::time::Instant::now();
            for _ in 0..10000 {
                player.process_into::<Audio>(&block, main, &mut out).unwrap();
                if i % 2 == 1 {
                    player.mix_device_outputs(&mut out, frames);
                }
                std::hint::black_box(&out);
            }
            timings[i % 2].push(start.elapsed().as_nanos() / 10000);
        }
        for t in &mut timings {
            t.sort_unstable();
        }
        println!(
            "{frames} frames, median ns/block: plain {}, device {}",
            timings[0][5], timings[1][5]
        );
    }
}
