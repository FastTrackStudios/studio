//! A timeline carries a position per device block as well as the events
//! within a block. All positions still in flight must fit in its delay.

use processor::{DelayLine, Format, Kind, Media, PortBuffer};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use transport::Timeline;

pub(super) enum EventLine {
    Other(DelayLine),
    Timeline(Box<Positions>),
}

pub(super) struct Positions {
    frames: u32,
    pending: <Timeline as Media>::Delay,
    dropped: Arc<AtomicU64>,
}

impl EventLine {
    pub(super) fn new(kind: Kind, frames: u32, format: &Format, block: u32, dropped: &Arc<AtomicU64>) -> Self {
        if !kind.is::<Timeline>() {
            return Self::Other(DelayLine::new(kind, frames, format));
        }
        let in_flight = Format {
            events: format.events.saturating_add(frames.div_ceil(block.max(1))),
            ..*format
        };
        Self::Timeline(Box::new(Positions {
            frames,
            pending: Timeline::delay_line(frames, &in_flight),
            dropped: dropped.clone(),
        }))
    }

    pub(super) fn frames(&self) -> u32 {
        match self {
            Self::Other(line) => line.frames(),
            Self::Timeline(line) => line.frames,
        }
    }

    pub(super) fn apply(&mut self, buffer: &mut PortBuffer, frames: u32) {
        match self {
            Self::Other(line) => line.apply(buffer, frames),
            Self::Timeline(line) => {
                if let Some(events) = buffer.get_mut::<Timeline>() {
                    let before = line.pending.dropped();
                    Timeline::delay(&mut line.pending, events, frames);
                    line.count(line.pending.dropped() - before);
                }
            }
        }
    }

    pub(super) fn deliver(&self, input: &mut PortBuffer, buffer: &PortBuffer, frames: u32) {
        if let Self::Timeline(line) = self
            && let Some(events) = input.get_mut::<Timeline>()
            && let Some(source) = buffer.get::<Timeline>()
        {
            let before = events.dropped();
            Timeline::merge(events, source, frames);
            line.count(events.dropped() - before);
        } else {
            input.merge_from(buffer, frames);
        }
    }
}

impl Positions {
    fn count(&self, lost: u64) {
        if lost != 0 {
            self.dropped.fetch_add(lost, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_overfull_delay_counts_the_missing_events_once() {
        let drops = Arc::new(AtomicU64::new(0));
        let format = Format {
            max_frames: 1024,
            channels: 2,
            events: 2,
        };
        let kind = Kind::of::<Timeline>();
        let mut line = EventLine::new(kind, 64, &format, 32, &drops);
        let mut scratch = PortBuffer::new(kind, &format);
        // Two positions plus two spare events fit. Six arrive before
        // any leave, as can happen with repeated short loop wraps.
        for _ in 0..3 {
            let events = scratch.get_mut::<Timeline>().unwrap();
            assert!(events.push(Default::default()));
            assert!(events.push(Default::default()));
            line.apply(&mut scratch, 16);
        }
        assert_eq!(drops.load(Ordering::Relaxed), 2);
        line.apply(&mut scratch, 16);
        assert_eq!(drops.load(Ordering::Relaxed), 2);
    }
}
