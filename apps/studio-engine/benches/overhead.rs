//! The graph's own cost per block: a chain of processors that do nothing,
//! run through the graph, against the same processors called one after the
//! other by hand on one pair of buffers.
//!
//! `cargo bench -p graph-assembly` (numbers in DESIGN.md)

use std::time::Instant;

use audio::Audio;
use divan::{Bencher, black_box};
use processor::Format;
use time::SampleRate;

const FORMAT: Format = Format {
    max_frames: 512,
    channels: 2,
    events: 64,
};
const RATE: SampleRate = SampleRate::constant(48_000);
use graph_engine::graph;
use processor::{Inputs, Kind, Outputs, Port, PortBuffer, Processor};
use time::Block;

fn main() {
    divan::main();
}

/// Audio in, audio out, and nothing done.
struct Empty;

impl Processor for Empty {
    fn name(&self) -> &'static str {
        "empty"
    }
    fn ports(&self) -> &[Port] {
        const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
        PORTS
    }
    fn process(&mut self, _: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        black_box((inputs.get::<Audio>(0).is_some(), outputs.get_mut::<Audio>(0).is_some()));
    }
}

const NODES: [usize; 3] = [10, 100, 1_000];

/// Through the graph: each processor's input filled from the one before,
/// its output emptied, one `dyn` call, timed.
#[divan::bench(consts = [64, 512], args = NODES)]
fn graph_chain<const FRAMES: u32>(bencher: Bencher, nodes: usize) {
    let (mut graph, mut processor) = graph(FORMAT, nodes);
    let ids: Vec<_> = (0..nodes).map(|_| graph.add(Empty).expect("room")).collect();
    for pair in ids.windows(2) {
        graph.connect(pair[0], "out", pair[1], "in").expect("audio to audio");
    }
    graph.commit().expect("nothing pending");
    let block = Block::new(0, FRAMES, RATE);
    processor.process(&block).expect("within the format");
    bencher.bench_local(|| processor.process(black_box(&block)));
}

/// By hand: the same processors, called in a fixed order on one pair of
/// buffers, with no graph, no copying and no timing.
#[divan::bench(consts = [64, 512], args = NODES)]
fn fixed_chain<const FRAMES: u32>(bencher: Bencher, nodes: usize) {
    let mut chain: Vec<Empty> = (0..nodes).map(|_| Empty).collect();
    let inputs = [PortBuffer::new(Kind::of::<Audio>(), &FORMAT)];
    let mut outputs = [PortBuffer::new(Kind::of::<Audio>(), &FORMAT)];
    let block = Block::new(0, FRAMES, RATE);
    bencher.bench_local(|| {
        for processor in &mut chain {
            processor.process(black_box(&block), &Inputs::new(&inputs), &mut Outputs::new(&mut outputs));
        }
    });
}

/// What timing one processor costs: two clock reads.
#[divan::bench]
fn clock_twice() -> std::time::Duration {
    let began = Instant::now();
    black_box(began.elapsed())
}
