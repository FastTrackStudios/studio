//! Keep a source and its follower running while the rest of the graph sleeps.
use super::{Audio, Block, Fill, GraphProcessor, Media, NodeId, run};
use processor::sleep::{SILENCE, Status, Tail};

/// Which part of this block the pump ran.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pumped {
    /// Nothing ran. Use ordinary processing, including any pending updates.
    Nothing,
    /// Only the clock and its follower ran. Other outlets are stale.
    Clock,
    /// The clock woke the graph and the whole block ran.
    Whole,
}

impl GraphProcessor {
    /// Run the clock and inspect its first output. If it remains idle,
    /// run just its follower (e.g. recording input). Otherwise complete
    /// this very block, reusing the clock output, including one-shot events.
    /// Only for a source with no inputs and a follower fed by it alone.
    pub fn pump<M: Media>(&mut self, block: &Block, clock: NodeId, follower: NodeId, idle: impl FnOnce(&M::Buffer) -> bool) -> Pumped {
        if self.held || self.changes_waiting() || block.frames > self.max_frames || clock == follower {
            return Pumped::Nothing;
        }
        // SAFETY: the entire schedule is ours until the next handover.
        let schedule = unsafe { &*self.core.schedule.get() };
        let index = |id| schedule.order.iter().position(|&node| node == id);
        let (Some(first), Some(second)) = (index(clock), index(follower)) else {
            return Pumped::Nothing;
        };
        // SAFETY: no worker or ahead pass is running. These reads end before run.
        let source = unsafe { &*schedule.steps[first].get() };
        let sink = unsafe { &*schedule.steps[second].get() };
        if !source.links.is_empty()
            || !source.feeds.is_empty()
            || !sink.feeds.is_empty()
            || sink.links.iter().any(|link| link.from != source.slot)
        {
            return Pumped::Nothing;
        }
        let budget = block.budget_nanos();
        // SAFETY: exclusive access as above. The source has no dependencies.
        unsafe { run(&self.core, schedule, first, &Fill::Whole, block, budget) };
        if self.output::<M>(clock, 0).is_some_and(idle) {
            // SAFETY: the follower has no other dependencies.
            unsafe { run(&self.core, schedule, second, &Fill::Whole, block, budget) };
            Pumped::Clock
        } else {
            // The size was checked before the clock ran.
            let _ = self.process_with(block, None, Some(first));
            Pumped::Whole
        }
    }

    /// Length of the declared tail if nothing moves any more: every running
    /// audio output holds one value, to [`SILENCE`]. An amp model's isn't
    /// zero when it hears nothing. What the device is given is the caller's
    /// to check. Only between whole blocks.
    pub fn quiet_tail(&self, frames: u32) -> Option<u64> {
        if self.held || frames > self.max_frames {
            return None;
        }
        // SAFETY: the caller owns every node, between blocks.
        let schedule = unsafe { &*self.core.schedule.get() };
        let mut tail = 0_u64;
        for id in &schedule.order {
            // SAFETY: no workers running, and the ahead pass holds nothing.
            let node = unsafe { &*self.core.slots()[id.slot() as usize].get() }.as_ref()?;
            for audio in node.outputs.iter().filter_map(|b| b.get::<Audio>()) {
                if !audio
                    .iter_channels()
                    .all(|c| c[..frames as usize].iter().all(|s| (s - c[0]).abs() <= SILENCE))
                {
                    return None;
                }
            }
            match node.processor.status() {
                Status::Tail(Tail::Infinite) => return None,
                Status::Tail(Tail::Finite(n)) => tail = tail.max(u64::from(n)),
                _ => {}
            }
        }
        Some(tail + u64::from(schedule.latency))
    }
}
