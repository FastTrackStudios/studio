//! One USB port's link: the frame clock, the frame on the wire, and the
//! port coming and going.
//!
//! [`Link::step`] does one thing (opens the port, waits for a frame's
//! deadline, or writes one frame) and is what the port's thread runs in a
//! loop; a test runs it by hand with a [`Port`] and a [`Pace`] of its own,
//! so the frame bytes, their order, the rate, a stalled write and an
//! unplug are all checked without a device or a sleep.
//!
//! A frame on the wire: break on, wait the break, break off, wait the mark
//! after break, the start code and the 512 slots, drain, then wait out the
//! time those bytes take at 250 kbaud (a driver can say "drained" while the
//! converter still holds bytes, and the next break would cut them off).

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dmx_out::{BAUD, BITS_PER_SLOT, CHANNELS, Levels, Usb, UsbDevice, UsbStatus};

/// How long a port that isn't there waits before it's looked for again.
pub const RETRY_SECONDS: f64 = 1.0;
/// Start code plus slots.
pub const FRAME_BYTES: usize = CHANNELS + 1;
/// DMX512's start code for dimmer data.
pub const START_CODE: u8 = 0;

/// An open serial port, as the link drives it.
pub trait Port: Send {
    /// Hold the line in break (`true`) or release it to mark (`false`).
    fn set_break(&mut self, on: bool) -> io::Result<()>;
    /// Write every byte, in order.
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// Wait until the driver has sent what was written.
    fn drain(&mut self) -> io::Result<()>;
}

/// Where ports are found: the machine's, or a test's.
pub trait Ports: Send + Sync {
    /// Open `device` at 250 kbaud 8N2: the port and the path it was found at.
    fn open(&self, device: &UsbDevice) -> io::Result<(Box<dyn Port>, String)>;
}

/// The link's clock: seconds, only ever going forward, and a wait.
pub trait Pace: Send {
    fn now(&self) -> f64;
    /// Wait until `at`, or less when the link is being stopped.
    fn wait_until(&self, at: f64);
}

/// The link's state the rest of the sender reads and writes. Every lock is
/// held only to copy a value: never across a write to the port.
#[derive(Debug, Default)]
pub struct Shared {
    latest: Mutex<Option<Levels>>,
    status: Mutex<UsbStatus>,
    error: Mutex<Option<String>>,
    /// Desk off or universe off: the port stays open, nothing is written.
    paused: AtomicBool,
    stop: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    /// The frame the port sends from now on, and again until another comes.
    /// Never waits on the port.
    pub fn offer(&self, levels: &Levels) {
        *lock(&self.latest) = Some(*levels);
    }

    pub fn status(&self) -> UsbStatus {
        lock(&self.status).clone()
    }

    /// Why the port isn't open, while it isn't.
    pub fn error(&self) -> Option<String> {
        lock(&self.error).clone()
    }

    pub fn pause(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
        if paused {
            // On again, it waits for what plays then: this was the light
            // when it was switched off.
            *lock(&self.latest) = None;
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// Seconds `bytes` take on the line at 250 kbaud, 11 bits each.
#[must_use]
pub fn wire_seconds(bytes: usize) -> f64 {
    f64::from(u32::try_from(bytes).unwrap_or(u32::MAX)) * f64::from(BITS_PER_SLOT) / f64::from(BAUD)
}

/// When the frame after one due at `due` that finished at `after` goes
/// out, and how many of the steady rate's slots were lost to a stall.
///
/// A frame that runs a little past its slot (the break's two ioctls, a
/// driver's drain returning late: on macOS's FTDI driver a frame took
/// about 28 ms against 40 Hz's 25) moves the clock to when it ended: the
/// next goes straight after it, and nothing is owed. Carrying that
/// lateness forward instead (the clock kept on its first grid) piled it up
/// until a whole period had gone and counted one lost every ninth frame or
/// so (`dropped` 122 of 1,160 on Voyager) though every frame went out.
/// Only a write that stalls a whole period past its slot loses slots: the
/// grid is kept then, so a stall counts each period it swallowed.
#[must_use]
pub fn next_due(due: f64, after: f64, period: f64) -> (f64, u64) {
    let next = due + period;
    let behind = ((after - next) / period + 1e-9).floor().max(0.0);
    if behind < 1.0 {
        return (next.max(after), 0);
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a whole, non-negative count of periods"
    )]
    let missed = behind as u64;
    (next + behind * period, missed)
}

/// `seconds` as whole microseconds, for the status.
fn micros(seconds: f64) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a frame's time, clamped to u32"
    )]
    let us = (seconds.max(0.0) * 1e6).min(f64::from(u32::MAX)) as u32;
    us
}

/// How a device is named in the desk's errors.
#[must_use]
pub fn describe(device: &UsbDevice) -> String {
    match device {
        UsbDevice::Serial(serial) => format!("USB serial {serial}"),
        UsbDevice::Path(path) => format!("USB port {path}"),
    }
}

/// One port's link. See the module's doc.
pub struct Link<P: Pace> {
    universe: u16,
    usb: Usb,
    period: f64,
    ports: Arc<dyn Ports>,
    pace: P,
    shared: Arc<Shared>,
    port: Option<Box<dyn Port>>,
    /// When the next frame goes out.
    due: f64,
    /// When a missing port is looked for again.
    retry_at: f64,
    ever_open: bool,
    frame: [u8; FRAME_BYTES],
}

impl<P: Pace> Link<P> {
    #[must_use]
    pub fn new(universe: u16, usb: Usb, ports: Arc<dyn Ports>, pace: P, shared: Arc<Shared>) -> Link<P> {
        let hz = if usb.hz > 0.0 { usb.hz } else { dmx_out::USB_HZ };
        Link {
            universe,
            period: 1.0 / f64::from(hz),
            usb,
            ports,
            due: pace.now(),
            retry_at: pace.now(),
            pace,
            shared,
            port: None,
            ever_open: false,
            frame: [START_CODE; FRAME_BYTES],
        }
    }

    /// Steps until [`Shared::stop`]; the port is closed on the way out.
    pub fn run(mut self) {
        while !self.shared.stopped() {
            self.step();
        }
        if let Some(port) = self.port.as_mut() {
            // Leaving the line at mark; the port closes when dropped either way.
            let _ = port.set_break(false);
        }
    }

    /// One thing: look for the port, wait for the next deadline, or write a
    /// frame.
    pub fn step(&mut self) {
        let now = self.pace.now();
        if self.port.is_none() {
            if now < self.retry_at {
                self.pace.wait_until(self.retry_at);
            } else {
                self.connect(now);
            }
            return;
        }
        if now < self.due {
            self.pace.wait_until(self.due);
            return;
        }
        let latest = *lock(&self.shared.latest);
        let Some(levels) = latest.filter(|_| !self.shared.paused.load(Ordering::Relaxed)) else {
            // Nothing to send yet, or held at the desk: the line rests at
            // mark, and the clock keeps its beat.
            self.due = now + self.period;
            return;
        };
        self.frame[1..].copy_from_slice(&levels);
        match self.write_frame() {
            Ok(()) => {
                let after = self.pace.now();
                let (due, missed) = next_due(self.due, after, self.period);
                self.due = due;
                let mut status = lock(&self.shared.status);
                status.written += 1;
                status.dropped += missed;
                status.frame_us = micros(after - now);
            }
            Err(error) => self.disconnect(now, &error),
        }
    }

    fn connect(&mut self, now: f64) {
        match self.ports.open(&self.usb.device) {
            Ok((port, path)) => {
                self.port = Some(port);
                self.due = now;
                *lock(&self.shared.error) = None;
                let mut status = lock(&self.shared.status);
                status.connected = true;
                status.path = Some(path);
                if self.ever_open {
                    status.reconnects += 1;
                }
                self.ever_open = true;
            }
            Err(error) => {
                self.retry_at = now + RETRY_SECONDS;
                *lock(&self.shared.error) = Some(format!(
                    "{} (universe {}): not connected: {error}",
                    describe(&self.usb.device),
                    self.universe
                ));
            }
        }
    }

    fn disconnect(&mut self, now: f64, error: &io::Error) {
        self.port = None;
        // Looked for again at once: a write that failed is often a port
        // that's just gone, and coming back is what's wanted.
        self.retry_at = now;
        lock(&self.shared.status).connected = false;
        *lock(&self.shared.error) = Some(format!(
            "{} (universe {}): not connected: {error}",
            describe(&self.usb.device),
            self.universe
        ));
    }

    fn write_frame(&mut self) -> io::Result<()> {
        let port = self.port.as_mut().expect("a frame is written only to an open port");
        port.set_break(true)?;
        self.pace.wait_until(self.pace.now() + f64::from(self.usb.break_us) / 1e6);
        port.set_break(false)?;
        self.pace.wait_until(self.pace.now() + f64::from(self.usb.mark_us) / 1e6);
        let start = self.pace.now();
        port.write_all(&self.frame)?;
        port.drain()?;
        self.pace.wait_until(start + wire_seconds(FRAME_BYTES));
        Ok(())
    }
}
