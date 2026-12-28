//! How fast a connection that carries sound may send.
//!
//! Sound needs little, and needs it now. Neither of QUIC's own answers
//! gives it that (`examples/measure.rs`, 1 % lost over an 80 ms round
//! trip): CUBIC, what the web uses, takes each lost packet for a full line
//! and slows below what the sound needs; BBR stops every few seconds to
//! see whether the line has got quicker, and the sound waits.
//!
//! So: CUBIC, but never less than sound takes. What's sent beyond that (a
//! document, a file) shares the line as everything on the web does. When a
//! line loses everything for a while, it's CUBIC's word alone again, until
//! something gets through.

use std::{any::Any, sync::Arc, time::Duration};

use noq_proto::{
    RttEstimator,
    congestion::{Controller, ControllerFactory, ControllerMetrics, Cubic, CubicConfig},
};
use web_time::Instant;

/// Bytes a second that sound may always take: stereo as 32-bit samples at
/// 48 kHz, half as much again for what's sent a second time.
const SOUND: u64 = 48_000 * 2 * 4 * 3 / 2;
/// Sound sent before anything is known of the line, and at the least.
const LEAST: u64 = 16 * 1_200;

#[derive(Debug, Default)]
pub struct Steady {
    cubic: Arc<CubicConfig>,
}

impl ControllerFactory for Steady {
    fn build(self: Arc<Self>, now: Instant, mtu: u16) -> Box<dyn Controller> {
        Box::new(Sending {
            cubic: Cubic::new(Arc::clone(&self.cubic), now, mtu),
            round_trip: Duration::ZERO,
            open: true,
        })
    }
}

#[derive(Debug, Clone)]
struct Sending {
    cubic: Cubic,
    /// The quickest there's been: a line that fills up isn't given more for
    /// having become slow.
    round_trip: Duration,
    /// Something got through since the line last lost everything.
    open: bool,
}

impl Sending {
    /// Bytes on the way when sound alone is sent: a round trip's, and a
    /// packet's wait for its answer.
    fn sound(&self) -> u64 {
        let on_the_way = self.round_trip * 2 + Duration::from_millis(25);
        LEAST.max((SOUND as f64 * on_the_way.as_secs_f64()) as u64)
    }
}

impl Controller for Sending {
    fn on_sent(&mut self, now: Instant, bytes: u64, largest: u64) {
        self.cubic.on_sent(now, bytes, largest);
    }

    fn on_ack(&mut self, now: Instant, sent: Instant, bytes: u64, number: u64, idle: bool, rtt: &RttEstimator) {
        self.open = true;
        self.round_trip = rtt.min();
        self.cubic.on_ack(now, sent, bytes, number, idle, rtt);
    }

    fn on_end_acks(&mut self, now: Instant, in_flight: u64, idle: bool, largest: Option<u64>) {
        self.cubic.on_end_acks(now, in_flight, idle, largest);
    }

    fn on_congestion_event(&mut self, now: Instant, sent: Instant, everything: bool, marked: bool, lost: u64, largest: u64) {
        self.open &= !everything;
        self.cubic.on_congestion_event(now, sent, everything, marked, lost, largest);
    }

    fn on_spurious_congestion_event(&mut self) {
        self.cubic.on_spurious_congestion_event();
    }

    fn on_mtu_update(&mut self, mtu: u16) {
        self.cubic.on_mtu_update(mtu);
    }

    fn window(&self) -> u64 {
        let cubic = self.cubic.window();
        if self.open { cubic.max(self.sound()) } else { cubic }
    }

    fn metrics(&self) -> ControllerMetrics {
        let mut metrics = self.cubic.metrics();
        metrics.congestion_window = self.window();
        metrics
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(self.clone())
    }

    fn initial_window(&self) -> u64 {
        self.cubic.initial_window()
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    #[test]
    fn losses_never_slow_it_below_what_sound_takes_until_all_is_lost() {
        let now = Instant::now();
        let mut sending = Arc::new(Steady::default()).build(now, 1_200);
        for n in 1..200 {
            let later = now + Duration::from_secs(n);
            sending.on_congestion_event(later, later, false, false, 1_200, n);
            assert!(sending.window() >= LEAST);
        }
        let later = now + Duration::from_secs(300);
        sending.on_congestion_event(later, later, true, false, 1_200, 300);
        assert!(sending.window() < LEAST, "a line that loses everything is left alone");
    }

    #[test]
    fn a_longer_line_holds_more_sound() {
        let sound = |ms| {
            let cubic = Cubic::new(Arc::default(), Instant::now(), 1_200);
            Sending {
                cubic,
                round_trip: Duration::from_millis(ms),
                open: true,
            }
            .sound()
        };
        assert_eq!(sound(0), LEAST);
        // 185 ms of 576 kB a second.
        assert_eq!(sound(80), 106_560);
    }
}
