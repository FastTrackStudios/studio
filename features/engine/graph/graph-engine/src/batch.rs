//! The ahead side can lend independent nodes to a synchronous processor
//! family. Store only schedule indices between blocks. State, controls and
//! audio stay in their owning nodes, including when a slot is reused.

use super::{Block, Core, Fill, Inputs, Node, Outputs, Schedule, pool, prepare};
use processor::{Batch, BatchLane};
use std::{mem::MaybeUninit, time::Instant};

const LIMIT: usize = 16;

pub(super) struct Group {
    batch: Option<Batch>,
    first: usize,
    rest: Vec<usize>,
}

/// # Safety
/// Called with the ahead side held, before any steps are running.
pub(super) unsafe fn plan(core: &Core, schedule: &Schedule, workers: usize) -> Vec<Vec<Group>> {
    let groups: Vec<Vec<Group>> = schedule
        .ahead_depths
        .iter()
        .map(|indices| {
            // Small jobs keep independent chains available for other workers,
            // even when the family declines and must process individually.
            let limit = if workers == 0 {
                LIMIT
            } else {
                indices.len().div_ceil(workers + 1).clamp(2, 4)
            };
            let mut jobs: Vec<Group> = Vec::new();
            for &i in indices {
                // SAFETY: only the ahead side accesses these steps and processors.
                let step = unsafe { &*schedule.steps[i].get() };
                let node = unsafe { &*core.slots()[step.slot].get() };
                let batch = node.as_ref().and_then(|node| node.processor.batch());
                if let Some(batch) = batch
                    && let Some(group) = jobs
                        .iter_mut()
                        .find(|g| g.rest.len() + 1 < limit && g.batch.is_some_and(|b| b.family == batch.family))
                {
                    group.rest.push(i);
                } else {
                    jobs.push(Group {
                        batch,
                        first: i,
                        rest: Vec::new(),
                    });
                }
            }
            jobs
        })
        .collect();
    if groups.iter().flatten().any(|g| !g.rest.is_empty()) {
        groups
    } else {
        Vec::new()
    }
}

pub(super) struct Round<'a> {
    pub core: &'a Core,
    pub schedule: &'a Schedule,
    pub jobs: &'a [Group],
    pub fill: &'a Fill<'a>,
    pub block: &'a Block,
}

// SAFETY: the jobs partition one ahead depth. As in Depth, no two
// steps share a node, and all dependencies are earlier, read-only depths.
unsafe impl Sync for Round<'_> {}

impl pool::Steps for Round<'_> {
    fn run(&self, index: usize) {
        let group = &self.jobs[index];
        let budget = self.block.budget_nanos();
        if group.rest.is_empty() {
            // SAFETY: an ordinary job owns one distinct step of this depth.
            unsafe { super::run(self.core, self.schedule, group.first, self.fill, self.block, budget) };
            return;
        }
        let mut nodes = [const { MaybeUninit::uninit() }; LIMIT];
        let mut count = 0;
        for s in std::iter::once(group.first).chain(group.rest.iter().copied()) {
            // SAFETY: each job runs once. Every node is unique in this depth.
            unsafe {
                prepare(self.core, self.schedule, s, self.fill, self.block, |node| {
                    nodes[count].write(node);
                    count += 1;
                });
            }
        }
        // SAFETY: exactly this prefix was filled above.
        let nodes = unsafe { nodes[..count].assume_init_mut() };
        let start = Instant::now();
        if count > 1 && group.batch.is_some_and(|batch| together(batch, self.block, nodes)) {
            // Share one measured time across the members. Count each node once.
            let share = start.elapsed().as_nanos() as u64 / count as u64;
            for node in nodes {
                let finish = Instant::now();
                node.processor.batch_finished(self.block, &Inputs::new(&node.inputs));
                node.recorder.record(share + finish.elapsed().as_nanos() as u64, budget);
            }
        } else {
            for node in nodes {
                super::process_node(node, self.block, budget);
            }
        }
    }
}

/// Every processor must still be ready. On refusal no controls, input
/// sums or delay lines are replayed.
fn together(batch: Batch, block: &Block, nodes: &mut [&mut Node]) -> bool {
    let mut lanes = [const { MaybeUninit::uninit() }; LIMIT];
    let count = nodes.len();
    for (lane, node) in lanes.iter_mut().zip(nodes) {
        let Some(state) = node.processor.batch_state() else { return false };
        lane.write(BatchLane {
            state,
            inputs: Inputs::new(&node.inputs),
            outputs: Outputs::new(&mut node.outputs),
        });
    }
    // SAFETY: every member of this bounded group lent its state.
    (batch.run)(block, unsafe { lanes[..count].assume_init_mut() })
}
