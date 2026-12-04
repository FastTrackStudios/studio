//! A real converter, for the owner to run with it plugged in: the port
//! named in `DMX_USB` (a path such as `/dev/ttyUSB0` or
//! `/dev/cu.usbserial-A10KXYZ1`, or `serial:<number>`), sending the levels
//! in `DMX_USB_LEVELS` (`1=255,2=128`; every other channel 0, so nothing
//! moves that wasn't asked to) for `DMX_USB_SECONDS` (10 by default), and
//! reporting every ten seconds and at the end: frames written and dropped,
//! the frame period (mean, least, most, and how many were more than 2 ms
//! late), the break as the driver held it, and reconnections (unplug it
//! and plug it in again while it runs). Ignored unless asked for:
//!
//! ```sh
//! DMX_USB=/dev/ttyUSB0 DMX_USB_LEVELS=1=255 DMX_USB_SECONDS=3600 \
//!     cargo test -p dmx-artnet --test device -- --ignored --nocapture
//! ```

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use dmx_artnet::usb::WallPace;
use dmx_artnet::usb::link::{Link, Port, Ports, Shared};
use dmx_artnet::usb::serial::SystemPorts;
use dmx_out::{CHANNELS, Usb, UsbDevice};

#[derive(Default)]
struct Timings {
    starts: Vec<f64>,
    breaks: Vec<f64>,
    break_on: Option<f64>,
}

/// The real port, with the time each frame started and each break lasted.
struct Timed {
    port: Box<dyn Port>,
    clock: Instant,
    timings: Arc<Mutex<Timings>>,
}

impl Port for Timed {
    fn set_break(&mut self, on: bool) -> io::Result<()> {
        let result = self.port.set_break(on);
        let now = self.clock.elapsed().as_secs_f64();
        let mut timings = self.timings.lock().unwrap();
        if on {
            timings.starts.push(now);
            timings.break_on = Some(now);
        } else if let Some(began) = timings.break_on.take() {
            timings.breaks.push(now - began);
        }
        result
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.port.write_all(bytes)
    }

    fn drain(&mut self) -> io::Result<()> {
        self.port.drain()
    }
}

struct TimedPorts {
    clock: Instant,
    timings: Arc<Mutex<Timings>>,
}

impl Ports for TimedPorts {
    fn open(&self, device: &UsbDevice) -> io::Result<(Box<dyn Port>, String)> {
        let (port, path) = SystemPorts.open(device)?;
        let timed = Timed {
            port,
            clock: self.clock,
            timings: self.timings.clone(),
        };
        Ok((Box::new(timed), path))
    }
}

fn levels(spec: &str) -> [u8; CHANNELS] {
    let mut levels = [0; CHANNELS];
    for pair in spec.split(',').filter(|p| !p.trim().is_empty()) {
        let (channel, level) = pair.split_once('=').expect("CHANNEL=LEVEL");
        let channel: usize = channel.trim().parse().expect("a channel 1 to 512");
        levels[channel - 1] = level.trim().parse().expect("a level 0 to 255");
    }
    levels
}

fn report(shared: &Shared, timings: &Timings, hz: f32) {
    let status = shared.status();
    let periods: Vec<f64> = timings.starts.windows(2).map(|w| w[1] - w[0]).collect();
    let period = 1.0 / f64::from(hz);
    let late = periods.iter().filter(|p| **p > period + 0.002).count();
    let mean = periods.iter().sum::<f64>() / periods.len().max(1) as f64;
    let (least, most) = periods.iter().fold((f64::MAX, 0.0_f64), |(l, m), p| (l.min(*p), m.max(*p)));
    let (break_least, break_most) = timings.breaks.iter().fold((f64::MAX, 0.0_f64), |(l, m), b| (l.min(*b), m.max(*b)));
    println!(
        "port {:?} connected {} | written {} dropped {} reconnects {} | period mean {:.2} ms, least {:.2}, most {:.2}, late >2 ms: {} | break as held {:.0} to {:.0} µs | {}",
        status.path,
        status.connected,
        status.written,
        status.dropped,
        status.reconnects,
        mean * 1e3,
        least * 1e3,
        most * 1e3,
        late,
        break_least * 1e6,
        break_most * 1e6,
        shared.error().unwrap_or_default(),
    );
}

#[test]
#[ignore = "needs a USB DMX converter: DMX_USB=<path or serial:NUMBER>"]
fn a_real_converter() {
    let named = std::env::var("DMX_USB").expect("DMX_USB names the port: a path, or serial:<number>");
    let device = match named.strip_prefix("serial:") {
        Some(serial) => UsbDevice::Serial(serial.to_string()),
        None => UsbDevice::Path(named),
    };
    let seconds: u64 = std::env::var("DMX_USB_SECONDS").map_or(10, |s| s.parse().expect("seconds"));
    let usb = Usb::new(device);
    usb.check().expect("the default timing fits");
    let hz = usb.hz;
    let shared = Arc::new(Shared::default());
    shared.offer(&levels(&std::env::var("DMX_USB_LEVELS").unwrap_or_default()));
    let timings = Arc::new(Mutex::new(Timings::default()));
    let ports = TimedPorts {
        clock: Instant::now(),
        timings: timings.clone(),
    };
    let link = Link::new(1, usb, Arc::new(ports), WallPace::new(shared.clone()), shared.clone());
    let thread = std::thread::spawn(move || link.run());
    let began = Instant::now();
    while began.elapsed().as_secs() < seconds {
        std::thread::park_timeout(std::time::Duration::from_secs(10).min(std::time::Duration::from_secs(seconds)));
        report(&shared, &timings.lock().unwrap(), hz);
    }
    shared.stop();
    thread.thread().unpark();
    thread.join().unwrap();
    report(&shared, &timings.lock().unwrap(), hz);
    assert_eq!(shared.status().dropped, 0, "no frame dropped");
}
