//! The lighting outlet: where the graph's DMX leaves it.
//!
//! The **processor** ([`DmxOutlet`]) takes every lighting player's DMX on
//! its one input (`in`, merged by the graph: latest takes precedence),
//! applies each block's events to the universes it holds, and, when they
//! changed, publishes them to the control side as one plain value (a
//! `#[state]`: copied, never allocated). At most [`MAX_UNIVERSES`]; an event
//! on another is counted and dropped.
//!
//! The **control side** ([`Forwarding`]) is one thread that offers the
//! latest universes to the DMX output service (`dmx_out::DmxOut::send`)
//! `hz` times a second, stamped with the clock's time; each universe's
//! limiter there decides what goes on the wire (a changed frame at most
//! `max_hz`, an unchanged one at least `keepalive_hz`). Where it sends is
//! set at any time ([`Target`]): nothing, the in-memory fake in tests, or
//! Art-Net and sACN (`dmx-artnet`) when an output is configured.

use std::{
    sync::{
        Arc, PoisonError, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use dmx::{CHANNELS, Dmx};
use dmx_out::{DmxOut, DmxOutRef, Frame};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, Clock, ClockRef};

/// The most universes the outlet holds.
pub const MAX_UNIVERSES: usize = dmx::UNIVERSES;

/// Every universe the outlet holds, as the control side reads them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lights {
    /// Which universe each slot is; `0` is a free slot (universes count from 1).
    pub numbers: [u16; MAX_UNIVERSES],
    pub levels: [[u8; CHANNELS]; MAX_UNIVERSES],
}

impl Default for Lights {
    fn default() -> Self {
        Lights {
            numbers: [0; MAX_UNIVERSES],
            levels: [[0; CHANNELS]; MAX_UNIVERSES],
        }
    }
}

impl Lights {
    /// The universes held, as the output service takes them.
    #[must_use]
    pub fn frame(&self, at: f64) -> Frame {
        Frame {
            at,
            universes: self.numbers.iter().zip(&self.levels).filter(|(n, _)| **n != 0).map(|(n, levels)| (*n, *levels)).collect(),
        }
    }

    /// Universe `number`'s levels, if it's held.
    #[must_use]
    pub fn universe(&self, number: u16) -> Option<&[u8; CHANNELS]> {
        self.numbers.iter().position(|n| *n == number && number != 0).map(|slot| &self.levels[slot])
    }
}

/// The lighting outlet.
#[architect::processor(name = "lighting outlet")]
pub struct DmxOutlet {
    /// The universes as the last block left them.
    #[init(Box::new(Lights::default()))]
    held: Box<Lights>,
    /// What the control side reads.
    #[state]
    #[init(Lights::default())]
    pub lights: Lights,
    #[init(0)]
    dropped_total: u64,
    /// Events on a universe past [`MAX_UNIVERSES`], ever.
    #[measure]
    pub dropped: u64,
}

const PORTS: &[Port] = &[Port::input::<Dmx>("in")];

impl Processor for DmxOutletProcessor {
    fn name(&self) -> &'static str {
        "lighting outlet"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, _: &Block, inputs: &Inputs<'_>, _: &mut Outputs<'_>) {
        let Some(events) = inputs.get::<Dmx>(0) else { return };
        if events.is_empty() {
            return;
        }
        let held = &mut *self.held;
        let mut dropped = 0;
        for event in events.iter().filter(|event| event.universe != 0) {
            let slot = match held.numbers.iter().position(|n| *n == event.universe) {
                Some(slot) => slot,
                None => match held.numbers.iter().position(|n| *n == 0) {
                    Some(free) => {
                        held.numbers[free] = event.universe;
                        free
                    }
                    None => {
                        dropped += 1;
                        continue;
                    }
                },
            };
            if let Some(level) = held.levels[slot].get_mut(usize::from(event.channel)) {
                *level = event.level;
            }
        }
        if dropped > 0 {
            self.dropped_total += dropped;
            self.dropped.set(self.dropped_total);
        }
        self.lights.set(*held);
    }
}

/// Where the outlet's DMX is sent; set at any time. Cheap to clone.
#[derive(Clone, Default)]
pub struct Target(Arc<RwLock<Option<DmxOutRef>>>);

impl Target {
    /// Send to `out` from now on; `None` sends nowhere.
    pub fn set(&self, out: Option<DmxOutRef>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = out;
    }

    #[must_use]
    pub fn get(&self) -> Option<DmxOutRef> {
        self.0.read().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// The outlet whose universes are forwarded; replaced when the graph makes
/// a new one. Cheap to clone.
#[derive(Clone, Default)]
pub struct Source(Arc<RwLock<Option<DmxOutletController>>>);

impl Source {
    pub fn set(&self, outlet: Option<DmxOutletController>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = outlet;
    }

    /// The universes the current outlet last published.
    #[must_use]
    pub fn lights(&self) -> Option<Lights> {
        self.0.read().unwrap_or_else(PoisonError::into_inner).as_ref().map(DmxOutletController::lights)
    }
}

/// Offer `source`'s universes to `target` once: what the forwarding thread
/// does each tick, for a test to call by hand.
pub fn forward_once(source: &Source, target: &Target, at: f64) {
    if let (Some(lights), Some(out)) = (source.lights(), target.get()) {
        out.send(lights.frame(at));
    }
}

/// The thread that offers the outlet's universes to the output service.
/// Stops when dropped.
pub struct Forwarding {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Forwarding {
    /// Offer `source`'s universes to `target` `hz` times a second, at
    /// `clock`'s time.
    #[must_use]
    pub fn start(source: Source, target: Target, clock: ClockRef, hz: f32) -> Forwarding {
        let stop = Arc::new(AtomicBool::new(false));
        let period = Duration::from_secs_f32(1.0 / hz.clamp(1.0, dmx_out::MAX_HZ));
        let stopping = stop.clone();
        let thread = thread::Builder::new()
            .name("dmx forwarding".into())
            .spawn(move || {
                while !stopping.load(Ordering::Relaxed) {
                    forward_once(&source, &target, clock.elapsed().0);
                    thread::park_timeout(period);
                }
            })
            .ok();
        Forwarding { stop, thread }
    }
}

impl Drop for Forwarding {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}
