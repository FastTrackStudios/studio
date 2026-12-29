//! The device, MIDI and recording clocks continue while a stopped mix sleeps.
use audio::AudioBuffer;
use graph::NodeId;
use graph_engine::{GraphProcessor, Pumped};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use time::Block;
use transport::{Timeline, TimelineEvent};

use crate::{Meters, guard::Guarded};

#[derive(Default)]
pub(crate) struct Wake {
    changed: AtomicBool,
    pub(crate) monitoring: AtomicBool,
    pub(crate) tapped: AtomicBool,
}

impl Wake {
    pub(crate) fn edited(&self, monitoring: bool) {
        self.monitoring.store(monitoring, Ordering::Relaxed);
        self.changed.store(true, Ordering::Release);
    }

    /// Something is about to sound that the graph can't see coming: a key
    /// struck by hand.
    pub(crate) fn struck(&self) {
        self.changed.store(true, Ordering::Release);
    }
}

pub(crate) struct Idle {
    clock: NodeId,
    capture: NodeId,
    wake: Arc<Wake>,
    meters: Meters,
    resets: u64,
    stopped: Option<TimelineEvent>,
    quiet: u64,
    draining: bool,
    asleep: bool,
}

impl Idle {
    pub(crate) fn new(clock: NodeId, capture: NodeId, wake: Arc<Wake>, meters: Meters) -> Self {
        Self {
            clock,
            capture,
            wake,
            meters,
            resets: 0,
            stopped: None,
            quiet: 0,
            draining: false,
            asleep: false,
        }
    }

    /// Called after MIDI delivery but before this block's graph dispatch.
    pub(crate) fn pump(
        &mut self,
        graph: &mut GraphProcessor,
        block: &Block,
        input: &AudioBuffer,
        midi: bool,
        guard: Option<&Guarded>,
    ) -> Pumped {
        if self.quiet == 0 {
            return Pumped::Nothing;
        }
        let resets = self.meters.measured_afresh();
        let changed = self.wake.changed.swap(false, Ordering::Acquire) || self.resets != resets;
        self.resets = resets;
        let live = self.wake.monitoring.load(Ordering::Relaxed)
            && input.iter_channels().any(|c| c[..block.frames as usize].iter().any(|&s| s != 0.));
        if changed
            || live
            || midi
            || self.wake.tapped.load(Ordering::Acquire)
            || graph.changes_waiting()
            || !graph.holds_everything()
            || guard.is_some_and(|g| !g.can_sleep())
        {
            self.quiet = 0;
            self.asleep = false;
        }
        if !self.asleep {
            return Pumped::Nothing;
        }
        graph.pump::<Timeline>(block, self.clock, self.capture, |events| {
            events.iter().next().copied() == self.stopped
        })
    }

    pub(crate) fn heard(&mut self, graph: &GraphProcessor, block: &Block) {
        self.asleep = false;
        let event = graph
            .output::<Timeline>(self.clock, 0)
            .and_then(|events| events.iter().next().copied());
        self.stopped = event.filter(|e| !e.playing);
        if self.stopped.is_none() || !graph.holds_everything() {
            self.draining = true;
            self.quiet = 0;
            return;
        }
        let Some(tail) = graph.quiet_tail(block.frames) else {
            self.draining = true;
            self.quiet = 0;
            return;
        };
        self.quiet = self.quiet.saturating_add(u64::from(block.frames));
        // Drain the three-second short-term loudness window after sound.
        // A newly opened, silent song has no previous readings to drain.
        let seconds = if self.draining { 3 } else { 1 };
        self.asleep = self.quiet >= tail + seconds * u64::from(block.rate.hz());
        if self.asleep {
            self.draining = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::SampleRate;
    use transport::{TransportAction, TransportState};

    #[test]
    fn control_only_edits_meter_resets_and_stopped_seeks_wake_now() {
        let rate = SampleRate::constant(48_000);
        let format = processor::Format {
            max_frames: 1024,
            channels: 2,
            events: 8,
        };
        let (mut graph, mut player) = graph_engine::graph_with_workers(format, 8, 0);
        let (control, processor) = transport_engine::transport(TransportState::new(rate, 120.0));
        let clock = graph.add(processor).unwrap();
        let follower = graph.add_outlet::<Timeline>().unwrap();
        graph.connect(clock, "timeline", follower, "in").unwrap();
        graph.commit().unwrap();
        let wake = Arc::new(Wake::default());
        let meters = Meters::default();
        let mut idle = Idle::new(clock, follower, wake.clone(), meters.clone());
        let input = AudioBuffer::new(2, 1024);
        let mut block = Block::new(0, 1024, rate);
        let mut step = || {
            let ran = idle.pump(&mut player, &block, &input, false, None);
            if ran == Pumped::Nothing {
                player.process(&block).unwrap();
            }
            if ran != Pumped::Clock {
                idle.heard(&player, &block);
            }
            block = block.next();
            ran
        };
        for i in 0..4 {
            for _ in 0..51 {
                step();
            }
            assert_eq!(step(), Pumped::Clock);
            match i {
                0 => wake.edited(false),
                1 => meters.measure_master_afresh(),
                2 => wake.tapped.store(true, Ordering::Release),
                _ => {
                    control.execute(TransportAction::Seek { seconds: 1. }).unwrap();
                    assert_eq!(step(), Pumped::Whole);
                    assert_eq!(control.state().position_at(control.now()).0, 48_000);
                    continue;
                }
            }
            assert_eq!(step(), Pumped::Nothing);
            wake.tapped.store(false, Ordering::Release);
        }
    }
}
