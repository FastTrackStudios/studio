//! What else may go to a device that's listening.
//!
//! A relay passes on everything for one device in turn, so a file that's
//! sent faster than the line takes it stands in front of the sound: the
//! sound then comes later and later, however little it needs itself. No
//! fixed speed is right for every line. What tells is the line's round trip,
//! which grows as soon as anything waits on the way. So a file begins slowly
//! where the line is a relay's, goes faster as long as nothing waits, and
//! gives way at once when something does.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use iroh::EndpointId;
use n0_future::time::Instant;

use crate::{Line, Route, home::Home};

/// Bytes a second, at the most and at the least: a file never stands still.
const MOST: f64 = 1_048_576.0;
const LEAST: f64 = 32_768.0;
/// How often it's looked at again.
const LOOKS: Duration = Duration::from_millis(500);
/// A round trip this much longer than the line's own is something waiting.
const WAITS: Duration = Duration::from_millis(40);
/// A listener who's gone this short a while is about to be back: their line
/// was full, and it's no time to fill it.
const BACK_SOON: Duration = Duration::from_secs(10);

/// For each device that listens, how fast anything else goes to it. Clone it
/// to share it.
#[derive(Clone)]
pub struct Beside {
    sound: Home,
    shares: Arc<Mutex<BTreeMap<EndpointId, Share>>>,
}

impl Beside {
    #[must_use]
    pub fn new(sound: Home) -> Beside {
        Beside {
            sound,
            shares: Arc::default(),
        }
    }

    /// The most bytes a second for `who` just now; none when they aren't
    /// listening, for as fast as it goes.
    #[must_use]
    pub fn at_most(&self, who: EndpointId) -> Option<u64> {
        let listening = self.sound.listeners().into_iter().find(|listener| listener.who == who);
        let now = Instant::now();
        let mut shares = self.shares.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(listening) = listening else {
            shares.retain(|_, share| now.duration_since(share.seen) < BACK_SOON);
            return shares.get(&who).map(Share::bytes);
        };
        let breaks = listening.report.map_or(0, |report| report.breaks);
        let share = shares.entry(who).or_insert_with(|| Share::new(listening.line, now));
        share.look(listening.line, breaks, now);
        Some(share.bytes())
    }
}

/// One device's.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Share {
    bytes: f64,
    route: Option<Route>,
    /// The line's round trip with nothing on the way.
    own: Option<Duration>,
    breaks: u64,
    seen: Instant,
    looked: Instant,
}

impl Share {
    pub(crate) fn new(line: Option<Line>, now: Instant) -> Share {
        let route = line.map(|line| line.route);
        Share {
            bytes: if route == Some(Route::Direct) { MOST } else { LEAST },
            route,
            own: line.map(|line| line.round_trip),
            breaks: 0,
            seen: now,
            looked: now,
        }
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.bytes as u64
    }

    /// The line is like this now, and the sound has broken `breaks` times.
    pub(crate) fn look(&mut self, line: Option<Line>, breaks: u64, now: Instant) {
        self.seen = now;
        let Some(line) = line else { return };
        if self.route != Some(line.route) {
            *self = Share {
                breaks: self.breaks,
                ..Share::new(Some(line), now)
            };
        }
        if now.duration_since(self.looked) < LOOKS {
            return;
        }
        self.looked = now;
        let own = self.own.map_or(line.round_trip, |own| own.min(line.round_trip));
        let waits = line.round_trip > own + WAITS;
        // One who begins anew counts from none again.
        let broke = breaks > self.breaks;
        self.breaks = breaks;
        self.bytes = if waits || broke { self.bytes / 2.0 } else { self.bytes * 1.1 }.clamp(LEAST, MOST);
        // A line that has really become longer is taken for what it is
        // within a few minutes.
        self.own = Some(own + (line.round_trip - own) / 120);
    }
}
