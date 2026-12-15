//! The graph's own cost per processor per block stays small: a loose bound,
//! so a busy machine never trips it and a real regression (an allocation, a
//! lock, a search per block) does. The measured numbers are in DESIGN.md,
//! from `cargo bench -p graph-assembly`.

use std::time::{Duration, Instant};

use crate::tests::graph::common::{FORMAT, RATE};
use audio::Audio;
use graph_engine::graph;
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;

/// Audio in, audio out, and nothing done: what's left is the graph.
struct Empty;

impl Processor for Empty {
    fn name(&self) -> &'static str {
        "empty"
    }
    fn ports(&self) -> &[Port] {
        const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
        PORTS
    }
    fn process(&mut self, _: &Block, _: &Inputs<'_>, _: &mut Outputs<'_>) {}
}

#[test]
#[ignore = "a speed, not a behaviour: run in release on an idle machine, `cargo test --release -p studio-engine --lib graph::overhead -- --ignored --nocapture` (the benchmark is benches/overhead.rs; PERF.md has the numbers)"]
fn the_graph_costs_little_per_processor_per_block() {
    const NODES: usize = 100;
    const BLOCKS: u32 = 2_000;
    let (mut graph, mut processor) = graph(FORMAT, NODES);
    let ids: Vec<_> = (0..NODES).map(|_| graph.add(Empty).unwrap()).collect();
    for pair in ids.windows(2) {
        graph.connect(pair[0], "out", pair[1], "in").unwrap();
    }
    graph.commit().unwrap();
    let mut block = Block::new(0, 64, RATE);
    processor.process(&block).unwrap(); // take the graph in

    let began = Instant::now();
    for _ in 0..BLOCKS {
        block = block.next();
        processor.process(&block).unwrap();
    }
    let per_node = began.elapsed() / (BLOCKS * NODES as u32);
    // Optimised, this is under 0.2 µs (DESIGN.md). Unoptimised test builds
    // are many times slower, so the bound is generous.
    assert!(per_node < Duration::from_micros(20), "{per_node:?} per processor per block");
}
