//! A USB port's link, stepped by hand against a fake port and a fake clock:
//! the frame's bytes and their order, the break before every frame, the
//! steady rate, a stalled write, and the port unplugged and plugged in
//! again. No device, no thread, no sleep.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use crate::usb::link::{FRAME_BYTES, Link, Pace, Port, Ports, RETRY_SECONDS, Shared, wire_seconds};
use dmx_out::{BREAK_US, CHANNELS, Levels, MARK_US, Usb, UsbDevice};

#[derive(Debug, Clone, PartialEq)]
enum Event {
    Break(bool),
    Write(Vec<u8>),
    Drain,
}

/// The fake world one link sees: a clock, what reached the port, and
/// whether the converter is plugged in.
#[derive(Default)]
struct World {
    now: Mutex<f64>,
    events: Mutex<Vec<(f64, Event)>>,
    unplugged: AtomicBool,
    opens: AtomicU32,
    /// Seconds the next write takes (a stall), once.
    stall: Mutex<f64>,
    /// Called during a write: what else happens while the port is busy.
    during_write: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl World {
    fn now(&self) -> f64 {
        *self.now.lock().unwrap()
    }

    fn log(&self, event: Event) {
        let now = self.now();
        self.events.lock().unwrap().push((now, event));
    }

    fn frames(&self) -> Vec<(f64, Vec<u8>)> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(at, e)| match e {
                Event::Write(bytes) => Some((*at, bytes.clone())),
                _ => None,
            })
            .collect()
    }
}

struct FakePace(Arc<World>);

impl Pace for FakePace {
    fn now(&self) -> f64 {
        self.0.now()
    }

    fn wait_until(&self, at: f64) {
        let mut now = self.0.now.lock().unwrap();
        *now = now.max(at);
    }
}

struct FakePort(Arc<World>);

impl FakePort {
    fn there(&self) -> io::Result<()> {
        if self.0.unplugged.load(Ordering::SeqCst) {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "the device is gone"))
        } else {
            Ok(())
        }
    }
}

impl Port for FakePort {
    fn set_break(&mut self, on: bool) -> io::Result<()> {
        self.there()?;
        self.0.log(Event::Break(on));
        Ok(())
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.there()?;
        self.0.log(Event::Write(bytes.to_vec()));
        if let Some(hook) = self.0.during_write.lock().unwrap().as_ref() {
            hook();
        }
        let stall = std::mem::take(&mut *self.0.stall.lock().unwrap());
        *self.0.now.lock().unwrap() += stall;
        Ok(())
    }

    fn drain(&mut self) -> io::Result<()> {
        self.there()?;
        self.0.log(Event::Drain);
        Ok(())
    }
}

struct FakePorts(Arc<World>);

impl Ports for FakePorts {
    fn open(&self, device: &UsbDevice) -> io::Result<(Box<dyn Port>, String)> {
        self.0.opens.fetch_add(1, Ordering::SeqCst);
        if self.0.unplugged.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no such port"));
        }
        assert_eq!(device, &UsbDevice::Serial("A10K".into()));
        Ok((Box::new(FakePort(self.0.clone())), "/dev/ttyUSB7".into()))
    }
}

fn link(usb: Usb) -> (Link<FakePace>, Arc<World>, Arc<Shared>) {
    let world = Arc::new(World::default());
    let shared = Arc::new(Shared::default());
    let link = Link::new(1, usb, Arc::new(FakePorts(world.clone())), FakePace(world.clone()), shared.clone());
    (link, world, shared)
}

fn port() -> Usb {
    Usb::new(UsbDevice::Serial("A10K".into()))
}

fn ramp() -> Levels {
    let mut levels = [0; CHANNELS];
    for (i, level) in levels.iter_mut().enumerate() {
        *level = u8::try_from(i % 251).unwrap() + 1;
    }
    levels
}

/// Steps until the fake clock reaches `until`.
fn run_until(link: &mut Link<FakePace>, world: &World, until: f64) {
    while world.now() < until {
        link.step();
    }
}

#[test]
fn a_frame_is_break_mark_start_code_slots_drain_in_that_order() {
    let (mut link, world, shared) = link(port());
    shared.offer(&ramp());
    run_until(&mut link, &world, 0.06);
    let events = world.events.lock().unwrap().clone();
    let mut expected_frame = vec![0_u8];
    expected_frame.extend_from_slice(&ramp());
    assert_eq!(expected_frame.len(), FRAME_BYTES);
    // Every frame, the same four steps, the break first.
    let one = [Event::Break(true), Event::Break(false), Event::Write(expected_frame), Event::Drain];
    let frames: Vec<&[(f64, Event)]> = events.chunks(4).collect();
    assert_eq!(frames.len(), 3, "0, 25 and 50 ms at 40 Hz");
    for frame in &frames {
        let steps: Vec<Event> = frame.iter().map(|(_, e)| e.clone()).collect();
        assert_eq!(steps, one);
        let (on, off, write) = (frame[0].0, frame[1].0, frame[2].0);
        assert!((off - on - f64::from(BREAK_US) / 1e6).abs() < 1e-12, "the break lasts its setting");
        assert!((write - off - f64::from(MARK_US) / 1e6).abs() < 1e-12, "then the mark after break");
    }
}

#[test]
fn the_break_and_mark_are_settings() {
    let (mut link, world, shared) = link(Usb {
        break_us: 1000,
        mark_us: 100,
        hz: 30.0,
        ..port()
    });
    shared.offer(&ramp());
    link.step(); // opens the port
    link.step(); // writes a frame
    let events = world.events.lock().unwrap().clone();
    assert!((events[1].0 - events[0].0 - 0.001).abs() < 1e-12);
    assert!((events[2].0 - events[1].0 - 0.0001).abs() < 1e-12);
}

#[test]
fn the_rate_is_steady_and_the_last_frame_is_sent_again() {
    let (mut link, world, shared) = link(port());
    shared.offer(&[7; CHANNELS]);
    run_until(&mut link, &world, 1.0);
    let frames = world.frames();
    assert_eq!(frames.len(), 40, "40 Hz for a second");
    for pair in frames.windows(2) {
        assert!((pair[1].0 - pair[0].0 - 0.025).abs() < 1e-9, "a frame every 25 ms: {pair:?}");
        assert_eq!(pair[1].1, pair[0].1, "nothing new offered: the last frame again");
    }
    // Each frame's write is followed by a wait for its 513 slots to leave.
    let first = frames[0].0;
    assert!(wire_seconds(FRAME_BYTES) > 0.022 && first + wire_seconds(FRAME_BYTES) <= frames[1].0);
    shared.offer(&[9; CHANNELS]);
    link.step();
    assert_eq!(world.frames().last().unwrap().1[1], 9, "a new frame goes at the next deadline");
    let status = shared.status();
    assert_eq!((status.written, status.dropped), (41, 0));
}

#[test]
fn nothing_is_written_before_the_first_frame_or_while_held() {
    let (mut link, world, shared) = link(port());
    run_until(&mut link, &world, 0.5);
    assert!(world.frames().is_empty(), "no frame offered yet: the line rests at mark");
    assert!(shared.status().connected);
    shared.offer(&[1; CHANNELS]);
    shared.pause(true);
    run_until(&mut link, &world, 1.0);
    assert!(world.frames().is_empty(), "held at the desk");
    assert!(shared.status().connected, "the port stays open while held");
    shared.pause(false);
    run_until(&mut link, &world, 1.05);
    assert!(world.frames().is_empty(), "not the light from before it was held");
    shared.offer(&[2; CHANNELS]);
    run_until(&mut link, &world, 1.1);
    assert!(!world.frames().is_empty());
}

#[test]
fn a_stalled_write_drops_frames_and_counts_them() {
    let (mut link, world, shared) = link(port());
    shared.offer(&[3; CHANNELS]);
    run_until(&mut link, &world, 0.05); // frames at 0 and 25 ms
    assert_eq!(shared.status().written, 2);
    *world.stall.lock().unwrap() = 0.1; // the write at 50 ms takes 100 ms
    run_until(&mut link, &world, 0.051);
    let status = shared.status();
    // 75, 100 and 125 ms passed while it wrote; 150 ms goes out, late but whole.
    assert_eq!((status.written, status.dropped), (3, 3));
    run_until(&mut link, &world, 1.0);
    let frames = world.frames();
    let after: Vec<f64> = frames.iter().map(|(at, _)| *at).filter(|at| *at > 0.2).collect();
    for pair in after.windows(2) {
        assert!((pair[1] - pair[0] - 0.025).abs() < 1e-9, "steady again: {pair:?}");
    }
    assert_eq!(shared.status().dropped, 3, "nothing more lost");
}

#[test]
fn an_offer_never_waits_on_a_write() {
    let (mut link, world, shared) = link(port());
    shared.offer(&[1; CHANNELS]);
    let offering = shared.clone();
    // While the port is writing, the lighting side offers the next frame:
    // if the link held the frame's lock across the write, this would never
    // return.
    *world.during_write.lock().unwrap() = Some(Box::new(move || offering.offer(&[2; CHANNELS])));
    run_until(&mut link, &world, 0.03);
    let frames = world.frames();
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].1[1], 1);
    assert_eq!(frames[1].1[1], 2, "the frame offered during the write goes next");
}

#[test]
fn unplugged_it_says_not_connected_and_comes_back_when_plugged_in() {
    let (mut link, world, shared) = link(port());
    shared.offer(&[5; CHANNELS]);
    run_until(&mut link, &world, 0.1);
    assert_eq!(shared.status().path.as_deref(), Some("/dev/ttyUSB7"));
    let before = shared.status().written;

    world.unplugged.store(true, Ordering::SeqCst);
    run_until(&mut link, &world, 0.2);
    let status = shared.status();
    assert!(!status.connected);
    assert_eq!(status.written, before, "nothing written while it's gone");
    let error = shared.error().expect("why it isn't open");
    assert!(error.contains("USB serial A10K (universe 1): not connected"), "{error}");
    let opens = world.opens.load(Ordering::SeqCst);
    run_until(&mut link, &world, 0.2 + 3.0 * RETRY_SECONDS);
    let looked = world.opens.load(Ordering::SeqCst) - opens;
    assert!((3..=4).contains(&looked), "looked for once a second, not in a spin: {looked}");

    // Meanwhile the show goes on: the lighting side still offers frames.
    shared.offer(&[6; CHANNELS]);
    world.unplugged.store(false, Ordering::SeqCst);
    let back = world.now();
    run_until(&mut link, &world, back + RETRY_SECONDS + 0.1);
    let status = shared.status();
    assert!(status.connected);
    assert_eq!(status.reconnects, 1);
    assert_eq!(shared.error(), None);
    assert!(status.written > before);
    assert_eq!(world.frames().last().unwrap().1[1], 6, "the latest frame, not a stale one");
}

#[test]
fn a_port_that_was_never_there_is_looked_for_and_found() {
    let (mut link, world, shared) = link(port());
    world.unplugged.store(true, Ordering::SeqCst);
    shared.offer(&[5; CHANNELS]);
    run_until(&mut link, &world, 2.5);
    assert!(!shared.status().connected);
    assert!(world.frames().is_empty());
    world.unplugged.store(false, Ordering::SeqCst);
    run_until(&mut link, &world, 3.6);
    let status = shared.status();
    assert!(status.connected);
    assert_eq!(status.reconnects, 0, "a first connection isn't a reconnection");
    assert!(!world.frames().is_empty());
}
