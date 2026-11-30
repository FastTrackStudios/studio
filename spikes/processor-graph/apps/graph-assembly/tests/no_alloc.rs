//! The whole graph's `process` never touches the allocator, not even while
//! another thread adds and removes processors, changes connections, moves a
//! fader and changes the show through the controllers.

architect::rt::count_allocations!();

mod common;

use std::sync::atomic::{AtomicBool, Ordering};

use common::{Demo, FIRST, demo};
use cue_player::{Cue, Trigger};
use gain::gain;
use graph_engine::{GraphController, GraphError};

/// Retry a commit until the real-time side has room, without sleeping.
fn commit(graph: &mut GraphController) {
    loop {
        match graph.commit() {
            Ok(()) => return,
            Err(GraphError::Busy { .. }) => std::thread::yield_now(),
            Err(other) => panic!("{other}"),
        }
    }
}

#[test]
fn the_graph_never_allocates_or_frees_while_it_is_being_rebuilt() {
    let Demo { mut graph, mut processor, kick_fader, cues, master, send, bus, .. } = demo();
    let done = AtomicBool::new(false);
    let edits = std::thread::scope(|scope| {
        let editor = scope.spawn(|| {
            let mut edits = 0u64;
            while !done.load(Ordering::Relaxed) {
                // Add a processor and feed it into the master.
                let extra = graph.add(gain(0.5).1).unwrap();
                graph.connect(extra, "out", master, "in").unwrap();
                commit(&mut graph);
                // Move the send from the bus to the master, and back.
                graph.disconnect(send, "out", bus, "in").unwrap();
                graph.connect(send, "out", master, "in").unwrap();
                commit(&mut graph);
                graph.disconnect(send, "out", master, "in").unwrap();
                graph.connect(send, "out", bus, "in").unwrap();
                // Remove the processor again.
                graph.remove(extra).unwrap();
                commit(&mut graph);
                // Values, as often as anyone likes.
                kick_fader.set_level((edits % 10) as f32 / 10.0);
                cues.follow(&[Cue { trigger: Trigger::At(edits * 64), universe: 1, channel: (edits % 512) as u16, level: 255 }]);
                edits += 3;
            }
            graph.collect();
            edits
        });

        // The real-time thread: at least 20,000 blocks, and until it has taken
        // in a few hundred changes while it was being counted.
        let applied = architect::rt::assert_no_alloc(|| {
            let mut block = FIRST;
            let mut blocks = 0u64;
            while blocks < 20_000 || (processor.changes_applied() < 300 && blocks < 5_000_000) {
                processor.process(&block).expect("blocks are within the format");
                block = block.next();
                blocks += 1;
            }
            processor.changes_applied()
        });
        done.store(true, Ordering::Relaxed);
        assert!(applied >= 300, "only {applied} changes reached the real-time side while it was counted");
        editor.join().expect("the editor thread finished")
    });
    assert!(edits >= 300);
}
