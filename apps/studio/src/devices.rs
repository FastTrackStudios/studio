//! What the engine's devices need driven, and the app drives: the MIDI
//! ports opened at start (`Engine::open_midi`), and from then on, every
//! few milliseconds, the control surfaces (`Engine::surface_tick`: what
//! each said, run; what each must show, sent) and the transport link
//! (`Engine::link_tick`: a followed clock moving the transport).
//!
//! [`Drive`] decides when a tick is due by a clock it's handed, so a test
//! steps it with a clock of its own; [`Driving`] runs it on a thread of its
//! own, by the MIDI ports' clock (`Engine::midi_now_us`), until dropped. The plug-in host needs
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
        Drive {
            engine,
            last: None,
            ticks: 0,
        }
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

/// [`Drive`] on a thread of its own, by `clock`, until dropped.
pub struct Driving {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

/// How often the sound card is looked after, and how many looks to a report
/// of the engine's ([`Engine::report`]).
const KEEP_EVERY: Duration = Duration::from_secs(1);
const REPORT_EVERY: u32 = 5;

impl Driving {
    pub fn start(engine: Arc<Engine>) -> Driving {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let keeping = engine.clone();
        let thread = std::thread::Builder::new()
            .name("studio devices".into())
            .spawn(move || {
                let mut drive = Drive::new(engine);
                while !stopping.load(Ordering::Acquire) {
                    let now = drive.engine.midi_now_us();
                    drive.at(now);
                    // The loop's own pace: the clock says when a tick is due.
                    std::thread::sleep(Duration::from_micros(EVERY_US / 4));
                }
            })
            .expect("a thread for the devices");
        // A device opened again takes a while, and so may a report: not on
        // the thread a followed clock is heard on.
        let stopping = stop.clone();
        let keeper = std::thread::Builder::new()
            .name("studio keeper".into())
            .spawn(move || {
                let mut looks = 0_u32;
                while !stopping.load(Ordering::Acquire) {
                    keeping.keep_device();
                    keeping.keep_links();
                    looks = looks.wrapping_add(1);
                    if looks.is_multiple_of(REPORT_EVERY) {
                        keeping.report();
                    }
                    // Unparked to stop.
                    std::thread::park_timeout(KEEP_EVERY);
                }
            })
            .expect("a thread to look after the sound card");
        Driving {
            stop,
            threads: vec![thread, keeper],
        }
    }
}

impl Drop for Driving {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for thread in self.threads.drain(..) {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

/// Open the MIDI ports and drive the devices: what the app does at start.
/// Keep what it returns for as long as the app runs.
pub fn start(engine: &Arc<Engine>) -> Driving {
    if let Err(why) = engine.open_system_midi() {
        // The app runs without MIDI.
        eprintln!("studio: no MIDI ({why})");
    }
    Driving::start(engine.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_devices_are_ticked_every_four_milliseconds_of_the_clock_and_no_more() {
        let engine = Arc::new(
            crate::start_engine(studio_engine::Config {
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
