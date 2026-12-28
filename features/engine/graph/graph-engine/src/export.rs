//! A block rendered ahead or printed offline. A long insert can hold up its own
//! bus, but should never hold up an unrelated track at the next depth.
use std::{
    collections::HashMap,
    sync::atomic::{AtomicUsize, Ordering},
};

use super::{
    Depth,
    pool::{Pool, Steps},
};

const BITS: usize = usize::BITS as usize;

struct Task {
    inputs: usize,
    waiting: AtomicUsize,
    outputs: Vec<usize>,
    rank: usize,
}

#[derive(Default)]
pub(super) struct Plan {
    tasks: Vec<Task>,
    pub(super) order: Vec<usize>,
    ready: Vec<AtomicUsize>,
    roots: Vec<usize>,
}

impl Plan {
    pub(super) fn new(nodes: impl Iterator<Item = (usize, Vec<usize>)>) -> Self {
        let mut indices = HashMap::<usize, usize>::new();
        let mut tasks = Vec::<Task>::new();
        for (slot, from) in nodes {
            let index = tasks.len();
            for source in &from {
                tasks[indices[source]].outputs.push(index);
            }
            indices.insert(slot, tasks.len());
            tasks.push(Task {
                inputs: from.len(),
                waiting: AtomicUsize::new(0),
                outputs: Vec::new(),
                rank: 0,
            });
        }
        // Steps are topological. Give first pick to the longest remaining
        // chain, retaining schedule order for ties.
        let mut lengths = vec![0; tasks.len()];
        for (i, task) in tasks.iter().enumerate().rev() {
            lengths[i] = 1 + task.outputs.iter().map(|&j| lengths[j]).max().unwrap_or(0);
        }
        let mut order: Vec<_> = (0..tasks.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(lengths[i]));
        let mut roots = vec![0; tasks.len().div_ceil(BITS)];
        for (rank, &i) in order.iter().enumerate() {
            tasks[i].rank = rank;
            if tasks[i].inputs == 0 {
                roots[rank / BITS] |= 1 << (rank % BITS);
            }
        }
        let ready = roots.iter().copied().map(AtomicUsize::new).collect();
        Self {
            tasks,
            order,
            ready,
            roots,
        }
    }

    pub(super) fn process(&self, pool: &mut Pool, depth: Depth<'_>) {
        for task in &self.tasks {
            task.waiting.store(task.inputs, Ordering::Relaxed);
        }
        for (word, &roots) in self.ready.iter().zip(&self.roots) {
            word.store(roots, Ordering::Relaxed);
        }
        pool.run(&Print { plan: self, depth }, pool.workers() + 1);
    }

    fn take(&self) -> Option<usize> {
        for (i, word) in self.ready.iter().enumerate() {
            let mut bits = word.load(Ordering::Relaxed);
            while bits != 0 {
                let bit = bits.trailing_zeros() as usize;
                let mask = 1 << bit;
                bits = word.fetch_and(!mask, Ordering::Acquire);
                if bits & mask != 0 {
                    return Some(i * BITS + bit);
                }
            }
        }
        None
    }
}

struct Print<'a> {
    plan: &'a Plan,
    depth: Depth<'a>,
}

impl Steps for Print<'_> {
    fn run(&self, _: usize) {
        // No barrier or wait for a missing worker. The last publisher
        // always looks for work again, even when every peer has left.
        // The ahead pool has other blocks to serve. Let idle helpers
        // leave immediately instead of spinning at the end of the job.
        let retries = if matches!(self.depth.fill, super::Fill::Ahead(_)) { 0 } else { 256 };
        let mut misses = 0;
        loop {
            if let Some(mut rank) = self.plan.take() {
                // Follow a private chain directly. There is exactly one
                // writer and no competing publisher for the next step.
                while matches!(self.depth.fill, super::Fill::Ahead(_))
                    && let [out] = self.plan.tasks[self.plan.order[rank]].outputs.as_slice()
                    && self.plan.tasks[*out].inputs == 1
                {
                    self.depth.run(rank);
                    rank = self.plan.tasks[*out].rank;
                }
                misses = 0;
                self.depth.run(rank);
                // Each producer releases its writes. The last one acquires
                // all earlier writes and publishes the consumer exactly once.
                for &out in &self.plan.tasks[self.plan.order[rank]].outputs {
                    let next = &self.plan.tasks[out];
                    if next.waiting.fetch_sub(1, Ordering::AcqRel) == 1 {
                        self.plan.ready[next.rank / BITS].fetch_or(1 << (next.rank % BITS), Ordering::Release);
                    }
                }
            } else if misses < retries {
                misses += 1;
                std::hint::spin_loop();
            } else {
                return;
            }
        }
    }
}
