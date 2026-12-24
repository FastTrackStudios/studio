//! The whole graph's `process` never touches the allocator, not even while
//! another thread adds and removes processors, changes connections, moves a
//! fader and changes the show through the controllers.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::tests::graph::common::{Demo, FIRST, demo};
use crate::tests::graph::toys::cue_player::{Cue, Trigger};
use crate::tests::graph::toys::gain::gain;
use graph::GraphError;
use graph_engine::GraphController;

/// Retry a commit until the real-time side has room, without sleeping.
/// Gives up (false) once the test is over, so a failing test fails instead
/// of waiting for a real-time side that has stopped.
fn commit(graph: &mut GraphController, done: &AtomicBool) -> bool {
    loop {
        match graph.commit() {
            Ok(()) => return true,
            Err(GraphError::Busy { .. }) if !done.load(Ordering::Relaxed) => std::thread::yield_now(),
            Err(GraphError::Busy { .. }) => return false,
            Err(other) => panic!("{other}"),
        }
    }
}

/// Says the test is over when dropped, even by a panic.
struct Over<'a>(&'a AtomicBool);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[test]
fn the_graph_never_allocates_or_frees_while_it_is_being_rebuilt() {
    let Demo {
        mut graph,
        mut processor,
        kick_fader,
        cues,
        master,
        send,
        bus,
        ..
    } = demo();
    let done = AtomicBool::new(false);
    let edits = std::thread::scope(|scope| {
        let editor = scope.spawn(|| {
            let mut edits = 0u64;
            while !done.load(Ordering::Relaxed) {
                // Add a processor and feed it into the master.
                let extra = graph.add(gain(0.5).1).unwrap();
                graph.connect(extra, "out", master, "in").unwrap();
                commit(&mut graph, &done);
                // Move the send from the bus to the master, and back.
                graph.disconnect(send, "out", bus, "in").unwrap();
                graph.connect(send, "out", master, "in").unwrap();
                commit(&mut graph, &done);
                graph.disconnect(send, "out", master, "in").unwrap();
                graph.connect(send, "out", bus, "in").unwrap();
                // Remove the processor again.
                graph.remove(extra).unwrap();
                commit(&mut graph, &done);
                // Values, as often as anyone likes.
                kick_fader.set_level((edits % 10) as f32 / 10.0);
                cues.follow(&[Cue {
                    trigger: Trigger::At(edits * 64),
                    universe: 1,
                    channel: (edits % 512) as u16,
                    level: 255,
                }]);
                edits += 3;
            }
            graph.collect();
            edits
        });

        // The real-time thread: at least 20,000 blocks, and until it has taken
        // in a few hundred changes while it was being counted.
        let over = Over(&done);
        let applied = architect::rt::assert_no_alloc(|| {
            let mut block = FIRST;
            let mut blocks = 0u64;
            while blocks < 20_000 || (processor.changes_applied() < 300 && blocks < 200_000) {
                processor.process(&block).expect("blocks are within the format");
                block = block.next();
                blocks += 1;
            }
            processor.changes_applied()
        });
        drop(over);
        assert!(
            applied >= 300,
            "only {applied} changes reached the real-time side while it was counted"
        );
        editor.join().expect("the editor thread finished")
    });
    assert!(edits >= 300);
}

/// Lanes of silence, made before the count: what a live block reads in
/// place of the nodes rendered ahead.
struct Silence(Vec<f32>);

impl graph_engine::LaneSource for Silence {
    fn lane(&self, _: usize) -> Option<&[f32]> {
        Some(&self.0)
    }
}

/// Buffer Guard's paths: every node but the master and the outlets asked
/// ahead, the ahead pass rendering on a thread of its own, and the device
/// thread playing the live steps from lanes, taking the ahead steps back
/// and handing them over again every 50 blocks. Neither thread touches the
/// allocator (the ahead pass once it has sized its lanes, at its first
/// render).
#[test]
fn buffer_guards_live_and_ahead_paths_never_allocate_or_free() {
    let Demo {
        mut graph,
        mut processor,
        master,
        outlets,
        ..
    } = demo();
    let nodes: Vec<_> = graph::Graph::description(&graph).nodes().to_vec();
    for node in nodes {
        if node != master && node != outlets.audio && node != outlets.dmx && node != outlets.video {
            graph.set_ahead(node, true).unwrap();
        }
    }
    graph.commit().unwrap();
    processor.process(&FIRST).unwrap();
    assert!(processor.has_ahead(), "something is rendered ahead");
    let mut pass = processor.ahead_pass(0);
    let done = AtomicBool::new(false);
    let silence = Silence(vec![0.0; FIRST.frames as usize * 2]);
    std::thread::scope(|scope| {
        let ahead = scope.spawn(|| {
            // Its first render sizes the lanes: outside the count.
            while !pass.begin() {
                std::hint::spin_loop();
                if done.load(Ordering::Relaxed) {
                    return 0u64;
                }
            }
            pass.process(&FIRST, &mut |_, _, _| {});
            pass.end();
            architect::rt::assert_no_alloc(|| {
                let (mut block, mut rendered) = (FIRST.next(), 0u64);
                while !done.load(Ordering::Relaxed) {
                    if pass.begin() {
                        pass.process(&block, &mut |_, _, _| {});
                        pass.end();
                        block = block.next();
                        rendered += 1;
                    } else {
                        std::hint::spin_loop();
                    }
                }
                rendered
            })
        });
        let over = Over(&done);
        let switches = architect::rt::assert_no_alloc(|| {
            let (mut block, mut switches) = (FIRST.next(), 0u64);
            assert!(processor.hand_over());
            for n in 0..20_000u64 {
                if n % 50 == 49 {
                    // Back, a block whole, and handed over again.
                    while !processor.take_back() {
                        std::hint::spin_loop();
                    }
                    processor.process(&block).expect("within the format");
                    let _ = processor.hand_over();
                    switches += 1;
                } else {
                    processor.process_live(&block, &silence).expect("within the format");
                }
                block = block.next();
            }
            switches
        });
        drop(over);
        let rendered = ahead.join().expect("the ahead thread finished");
        assert!(switches >= 300, "{switches} switches");
        assert!(rendered > 0, "the ahead pass rendered");
    });
}
