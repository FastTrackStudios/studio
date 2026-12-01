//! What the engine's devices need driven, and the app drives: the MIDI
//! ports opened at start (`Engine::open_midi`), and from then on, every
//! few milliseconds, the control surfaces (`Engine::surface_tick`: what
//! each said, run; what each must show, sent) and the transport link
//! (`Engine::link_tick`: a followed clock moving the transport).
//!
//! [`Drive`] decides when a tick is due by a clock it's handed, so a test
//! steps it with a clock of its own; [`Driving`] runs it on a thread of its
//! own, by the MIDI ports' clock, until dropped. The plug-in host needs
//! nothing: its main thread is its own (`clap-host`).

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

use studio_engine::Engine;

/// How often the surfaces and the link are ticked.
pub const EVERY_US: u64 = 4_000;

/// When the engine's devices are ticked, by a clock it's handed.
pub struct Drive {
    engine: Arc<Engine>,
    last: Option<u64>,
    /// Ticks so far.
    pub ticks: u64,
}

impl Drive {
    pub fn new(engine: Arc<Engine>) -> Drive {
        Drive { engine, last: None, ticks: 0 }
    }

    /// At `now_us` (the MIDI ports' clock): tick if [`EVERY_US`] has passed
    /// since the last (or it never has). Whether it ticked.
    pub fn at(&mut self, now_us: u64) -> bool {
        if self.last.is_some_and(|last| now_us < last + EVERY_US) {
            return false;
        }
        self.last = Some(now_us);
        self.engine.surface_tick();
        self.engine.link_tick(now_us);
        self.ticks += 1;
        true
    }
}

/// The MIDI ports, opened and handed to the engine. `None` (and why, on
/// stderr) where the computer's MIDI won't open: the app runs without it.
pub fn open_midi(engine: &Engine) -> Option<Arc<midi_ports::MidiPorts>> {
    match midi_ports::MidiPorts::new("Studio", midi_ports::Clock::monotonic()) {
        Ok(ports) => {
            let ports = Arc::new(ports);
            engine.open_midi(ports.clone());
            Some(ports)
        }
        Err(why) => {
            eprintln!("studio: no MIDI ({why})");
            None
        }
    }
}

/// [`Drive`] on a thread of its own, by `clock`, until dropped.
pub struct Driving {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Driving {
    pub fn start(engine: Arc<Engine>, clock: midi_ports::Clock) -> Driving {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let thread = std::thread::Builder::new()
            .name("studio devices".into())
            .spawn(move || {
                let mut drive = Drive::new(engine);
                while !stopping.load(Ordering::Acquire) {
                    drive.at(clock.now_us());
                    // The loop's own pace: the clock says when a tick is due.
                    std::thread::sleep(Duration::from_micros(EVERY_US / 4));
                }
            })
            .expect("a thread for the devices");
        Driving { stop, thread: Some(thread) }
    }
}

impl Drop for Driving {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Open the MIDI ports and drive the devices: what the app does at start.
/// Keep what it returns for as long as the app runs.
pub fn start(engine: &Arc<Engine>) -> Driving {
    let clock = open_midi(engine).map_or_else(midi_ports::Clock::monotonic, |ports| ports.clock().clone());
    Driving::start(engine.clone(), clock)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_devices_are_ticked_every_four_milliseconds_of_the_clock_and_no_more() {
        let engine = Arc::new(
            studio_engine::start(studio_engine::Config {
                output: studio_engine::Output::Offline,
                ..studio_engine::Config::default()
            })
            .unwrap(),
        );
        let mut drive = Drive::new(engine);
        // A millisecond at a time for twenty: ticks at 0, 4, 8, 12, 16, 20.
        let ticked: Vec<u64> = (0..=20).map(|ms| ms * 1_000).filter(|now| drive.at(*now)).collect();
        assert_eq!(ticked, [0, 4_000, 8_000, 12_000, 16_000, 20_000]);
        assert_eq!(drive.ticks, 6);
        // A clock that jumped on (the machine slept): one tick, not a burst.
        assert!(drive.at(1_000_000));
        assert!(!drive.at(1_002_000));
    }
}
