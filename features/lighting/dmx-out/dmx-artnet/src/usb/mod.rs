//! DMX out of a USB serial port: an FTDI "Open DMX" converter (DSD TECH's
//! SH-RS09B, Enttec's Open DMX and their kind), where the computer makes
//! the whole frame: 250 kbaud 8N2, a break, a mark after break, the start
//! code and 512 slots, again and again at a steady rate.
//!
//! Each port has a thread of its own ([`link::Link`]) that sends the last
//! frame it was offered at the output's `hz`, whether or not it changed.
//! What it's offered is what passed the universe's rate rule in
//! [`crate::Sender::send`] (one limiter per universe, shared with sACN and
//! Art-Net), offered from the outlet's forwarding thread by a copy under a
//! lock nothing holds across a write: the lighting tick never waits on a
//! port. A port that isn't there, or goes, is "not connected" in the
//! status and is looked for again every second until it's back.

pub mod link;
pub mod serial;

use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use dmx_out::{Levels, OutputKind, Outputs, Usb, UsbDevice, UsbStatus};

use link::{Pace, Port, Ports, Shared};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ports for a sender that must touch none: every port is missing.
pub struct NoPorts;

impl Ports for NoPorts {
    fn open(&self, _: &UsbDevice) -> io::Result<(Box<dyn Port>, String)> {
        Err(io::Error::new(io::ErrorKind::NotFound, "this sender opens no USB ports"))
    }
}

/// The wall clock, waiting by sleeping (short waits: a break, a mark) or
/// parking (long ones, so a stop wakes it).
pub struct WallPace {
    start: Instant,
    shared: Arc<Shared>,
}

impl WallPace {
    /// From now, stopping its waits when `shared` is stopped.
    #[must_use]
    pub fn new(shared: Arc<Shared>) -> WallPace {
        WallPace {
            start: Instant::now(),
            shared,
        }
    }
}

impl Pace for WallPace {
    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn wait_until(&self, at: f64) {
        loop {
            let left = at - self.now();
            if left <= 0.0 || self.shared.stopped() {
                return;
            }
            let wait = Duration::from_secs_f64(left);
            if left > 0.002 {
                thread::park_timeout(wait);
            } else {
                // At least this long: a break or a mark may run over, never short.
                thread::sleep(wait);
            }
        }
    }
}

struct Running {
    usb: Usb,
    shared: Arc<Shared>,
    thread: Option<Thread>,
}

impl Drop for Running {
    /// Stopped, never joined: a write stalled on a dying port must not hold
    /// up whoever changed the outputs. The thread ends at its next wait and
    /// closes the port; a new link to the same port finds it busy until
    /// then and looks again a second later.
    fn drop(&mut self) {
        self.shared.stop();
        if let Some(thread) = &self.thread {
            thread.unpark();
        }
    }
}

/// Every USB port the outputs send to, each on its own thread.
pub struct UsbPorts {
    ports: Arc<dyn Ports>,
    running: Arc<Mutex<BTreeMap<u16, Running>>>,
}

impl UsbPorts {
    #[must_use]
    pub fn new(ports: Arc<dyn Ports>) -> UsbPorts {
        UsbPorts {
            ports,
            running: Arc::default(),
        }
    }

    /// Start, keep or stop each port's link to match `outputs`. A port whose
    /// settings didn't change keeps its link (and its counts); one held at
    /// the desk or with its universe off stays open and writes nothing.
    pub fn follow(&self, outputs: &Outputs) {
        let mut running = lock(&self.running);
        let wanted: BTreeMap<u16, (&Usb, bool)> = outputs
            .all()
            .filter_map(|output| {
                let usb = output.kinds.iter().find_map(OutputKind::usb)?;
                Some((output.universe, (usb, outputs.enabled && output.enabled)))
            })
            .collect();
        running.retain(|universe, link| wanted.get(universe).is_some_and(|(usb, _)| **usb == link.usb));
        for (universe, (usb, on)) in wanted {
            let link = running.entry(universe).or_insert_with(|| self.start(universe, usb.clone()));
            link.shared.pause(!on);
        }
    }

    fn start(&self, universe: u16, usb: Usb) -> Running {
        let shared = Arc::new(Shared::default());
        let link = link::Link::new(
            universe,
            usb.clone(),
            Arc::clone(&self.ports),
            WallPace::new(Arc::clone(&shared)),
            Arc::clone(&shared),
        );
        let thread = thread::Builder::new()
            .name(format!("dmx usb {universe}"))
            .spawn(move || link.run())
            .map(|handle| handle.thread().clone());
        Running {
            usb,
            shared,
            thread: thread.ok(),
        }
    }

    /// A handle the sender's loopback holds, offering each frame that
    /// passed the rate rule to its universe's port. Never waits on a port.
    #[must_use]
    pub fn offering(&self) -> Offering {
        Offering(Arc::clone(&self.running))
    }

    /// `universe`'s port: its state, and why it isn't open while it isn't.
    #[must_use]
    pub fn status(&self, universe: u16) -> Option<(UsbStatus, Option<String>)> {
        lock(&self.running)
            .get(&universe)
            .map(|link| (link.shared.status(), link.shared.error()))
    }
}

/// [`UsbPorts::offer`] from a sender's loopback.
#[derive(Clone)]
pub struct Offering(Arc<Mutex<BTreeMap<u16, Running>>>);

impl Offering {
    pub fn offer(&self, universe: u16, levels: &Levels) {
        if let Some(link) = lock(&self.0).get(&universe) {
            link.shared.offer(levels);
        }
    }
}
