//! The device, MIDI and recording clocks continue while a stopped mix sleeps.
use audio::AudioBuffer;
use graph::NodeId;
use graph_engine::{GraphProcessor, Pumped};
use processor::sleep::SILENCE;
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
    /// Invalidate the playback boundary when the mix follows a document edit.
    pub(crate) revision: std::sync::atomic::AtomicU64,
    /// Consecutive silent output frames, including while playing. The
    /// control thread can wait for the last echo without polling meters.
    pub(crate) silent_frames: std::sync::atomic::AtomicU64,
    /// Blocks the mix rested through.
    #[cfg(test)]
    pub(crate) rested: std::sync::atomic::AtomicU64,
}

impl Wake {
    pub(crate) fn edited(&self, monitoring: bool) {
        self.revision.fetch_add(1, Ordering::Release);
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
        let ran = graph.pump::<Timeline>(block, self.clock, self.capture, |events| {
            events.iter().next().copied() == self.stopped
        });
        #[cfg(test)]
        if ran == Pumped::Clock {
            self.wake.rested.fetch_add(1, Ordering::Relaxed);
        }
        ran
    }

    /// After a block that ran whole: `out` is what the device was given.
    pub(crate) fn heard(&mut self, graph: &GraphProcessor, block: &Block, out: &AudioBuffer) {
        self.asleep = false;
        let event = graph
            .output::<Timeline>(self.clock, 0)
            .and_then(|events| events.iter().next().copied());
        self.stopped = event.filter(|e| !e.playing);
        let quiet = out
            .iter_channels()
            .all(|c| c[..block.frames as usize].iter().all(|s| s.abs() <= SILENCE));
        let silent = if quiet {
            self.wake
                .silent_frames
                .load(Ordering::Relaxed)
                .saturating_add(u64::from(block.frames))
        } else {
            0
        };
        self.wake.silent_frames.store(silent, Ordering::Relaxed);
        if self.stopped.is_none() || !quiet || !graph.holds_everything() {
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
                idle.heard(&player, &block, &input);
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

    /// An amp model's bias inside the mix lets it rest; one the device hears
    /// doesn't.
    #[test]
    fn a_bias_keeps_the_mix_awake_only_where_it_is_heard() {
        struct Adds(f32);
        impl processor::Processor for Adds {
            fn name(&self) -> &'static str {
                "adds"
            }
            fn ports(&self) -> &[processor::Port] {
                const PORTS: &[processor::Port] = &[
                    processor::Port::input::<audio::Audio>("in"),
                    processor::Port::output::<audio::Audio>("out"),
                ];
                PORTS
            }
            fn process(&mut self, block: &Block, inputs: &processor::Inputs<'_>, outputs: &mut processor::Outputs<'_>) {
                let sound = outputs.get_mut::<audio::Audio>(0).unwrap().channel_mut(0);
                sound[..block.frames as usize].fill(self.0);
                if let Some(input) = inputs.get::<audio::Audio>(0) {
                    sound.iter_mut().zip(input.channel(0)).for_each(|(sample, heard)| *sample += heard);
                }
            }
        }
        let rate = SampleRate::constant(48_000);
        let format = processor::Format {
            max_frames: 1024,
            channels: 2,
            events: 8,
        };
        for (after, rests) in [(-0.01, true), (0., false)] {
            let (mut graph, mut player) = graph_engine::graph_with_workers(format, 8, 0);
            let (_control, processor) = transport_engine::transport(TransportState::new(rate, 120.0));
            let clock = graph.add(processor).unwrap();
            let follower = graph.add_outlet::<Timeline>().unwrap();
            graph.connect(clock, "timeline", follower, "in").unwrap();
            let (amp, eq) = (graph.add(Adds(0.01)).unwrap(), graph.add(Adds(after)).unwrap());
            let device = graph.add_outlet::<audio::Audio>().unwrap();
            graph.connect(amp, "out", eq, "in").unwrap();
            graph.connect(eq, "out", device, "in").unwrap();
            graph.commit().unwrap();
            let mut idle = Idle::new(clock, follower, Arc::default(), Meters::default());
            let (input, mut out) = (AudioBuffer::new(2, 1024), AudioBuffer::new(2, 1024));
            let mut block = Block::new(0, 1024, rate);
            let mut last = Pumped::Nothing;
            for _ in 0..200 {
                last = idle.pump(&mut player, &block, &input, false, None);
                if last == Pumped::Nothing {
                    player.process_into::<audio::Audio>(&block, device, &mut out).unwrap();
                    idle.heard(&player, &block, &out);
                }
                block = block.next();
            }
            assert_eq!(last == Pumped::Clock, rests, "the device hears {}", 0.01 + after);
        }
    }
}
