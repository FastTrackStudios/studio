//! Two depths, each with independent state, a change inside a block and
//! refusal before and after gathering. Compare with the ordinary pass.

use super::{RATE, Tone, format};
use crate::graph;
use audio::Audio;
use processor::{Batch, BatchLane, Inputs, Outputs, Port, Processor};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::Relaxed},
};
use time::Block;

struct Filter {
    depth: usize,
    memory: f32,
    finishes: Arc<AtomicUsize>,
    decline: bool,
}

fn run(block: &Block, lanes: &mut [BatchLane<'_>]) -> bool {
    if block.start == 1024 {
        return false;
    }
    let mut depth = None;
    for lane in lanes {
        let filter = lane.state.downcast_mut::<Filter>().unwrap();
        assert_eq!(*depth.get_or_insert(filter.depth), filter.depth);
        filter.process(block, &lane.inputs, &mut lane.outputs);
    }
    true
}

impl Processor for Filter {
    fn name(&self) -> &'static str {
        "filter"
    }
    fn ports(&self) -> &[Port] {
        const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
        PORTS
    }
    fn batch(&self) -> Option<Batch> {
        Some(Batch::new::<Self>(run))
    }
    fn batch_state(&mut self) -> Option<&mut dyn core::any::Any> {
        if self.decline { None } else { Some(self) }
    }
    fn batch_finished(&mut self, _: &Block, _: &Inputs<'_>) {
        self.finishes.fetch_add(1, Relaxed);
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let input = inputs.get::<Audio>(0).unwrap().channel(0);
        let output = outputs.get_mut::<Audio>(0).unwrap().channel_mut(0);
        for i in 0..block.frames as usize {
            let gain = if block.start + i as u64 >= 373 { 0.25 } else { 0.75 };
            self.memory = self.memory * 0.5 + gain * input[i];
            output[i] = self.memory;
        }
    }
}

fn render(workers: usize, grouped: bool, decline: bool) -> Vec<f32> {
    let (mut control, mut device) = graph(format(16), 48);
    let mut pass = device.ahead_pass(workers);
    if grouped {
        pass = pass.with_batches();
    }
    let finishes = Arc::new(AtomicUsize::new(0));
    let mut samples = Vec::new();
    let mut chains = Vec::new();
    for (round, order) in [[1, 2, 3, 4, 5], [4, 2, 6, 1, 5]].into_iter().enumerate() {
        for node in chains.drain(..) {
            control.remove(node).unwrap();
        }
        for step in order {
            let mut source = control.add(Tone { n: 0, step }).unwrap();
            chains.push(source);
            control.set_ahead(source, true).unwrap();
            for depth in 0..3 {
                let node = control
                    .add(Filter {
                        depth,
                        memory: 0.,
                        finishes: finishes.clone(),
                        decline: decline && step == 2,
                    })
                    .unwrap();
                control.connect(source, "out", node, "in").unwrap();
                control.set_ahead(node, depth < 2).unwrap();
                chains.push(node);
                source = node;
            }
        }
        control.commit().unwrap();
        device.process(&Block::new(0, 64, RATE)).unwrap();
        assert!(device.hand_over());
        assert!(pass.begin());
        pass.process(&Block::new(0, 64, RATE), &mut |_, _, _| {});
        finishes.store(0, Relaxed);
        for start in [64, 1024] {
            let block = Block::new(start, 960, RATE);
            architect::rt::assert_no_alloc(|| pass.process(&block, &mut |_, _, _| {}));
            for lane in 0..5 {
                samples.extend_from_slice(&pass.lane(lane).unwrap().channel(0)[..960]);
            }
            assert_eq!(
                finishes.load(Relaxed),
                match (grouped, workers, decline) {
                    (false, _, _) => 0,
                    (true, 0, false) => 10,
                    (true, 0, true) => 0,
                    (true, _, false) => 8,
                    (true, _, true) => 4,
                },
                "generation {round}"
            );
        }
        pass.end();
        assert!(device.take_back());
    }
    samples
}

#[test]
fn independent_groups_match_with_workers_reassignment_and_refusal_and_allocates_nothing() {
    let ordinary = render(0, false, false);
    assert!(ordinary.iter().any(|&v| v != 0.));
    for workers in [0, 2] {
        for decline in [false, true] {
            assert_eq!(render(workers, true, decline), ordinary);
        }
    }
}
