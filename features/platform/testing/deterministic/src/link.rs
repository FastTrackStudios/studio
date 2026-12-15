//! A fake one-way connection: what is sent arrives after a delay, or is
//! lost, both chosen by the seed and timed on a [`ManualClock`].

use std::{collections::BTreeMap, fmt, time::Duration};

use crate::{ManualClock, Rng, Seed};

/// How long a message takes, from `min` to `max` inclusive, chosen per
/// message. Built only with `min <= max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delay {
    min: Duration,
    max: Duration,
}

impl Delay {
    /// Every message takes exactly `d`.
    #[must_use]
    pub const fn fixed(d: Duration) -> Delay {
        Delay { min: d, max: d }
    }

    /// Each message takes between `min` and `max`; `None` when `min > max`.
    #[must_use]
    pub fn between(min: Duration, max: Duration) -> Option<Delay> {
        (min <= max).then_some(Delay { min, max })
    }

    fn pick(self, rng: &mut Rng) -> Duration {
        let spread = u64::try_from((self.max - self.min).as_nanos()).unwrap_or(u64::MAX);
        self.min + Duration::from_nanos(rng.below(spread.saturating_add(1)))
    }
}

/// The share of messages lost, from none to all. Built only in `0..=1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loss(f64);

impl Loss {
    /// Nothing is lost.
    pub const NONE: Loss = Loss(0.0);

    /// `percent` in a hundred are lost; `None` above 100.
    #[must_use]
    pub fn percent(percent: u8) -> Option<Loss> {
        (percent <= 100).then(|| Loss(f64::from(percent) / 100.0))
    }

    /// The share, from 0 to 1.
    #[must_use]
    pub fn fraction(self) -> f64 {
        self.0
    }
}

/// What a link does to what goes through it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Conditions {
    pub delay: Delay,
    pub loss: Loss,
}

impl Conditions {
    /// Instant and lossless: what's sent is there to receive at once.
    pub const PERFECT: Conditions = Conditions {
        delay: Delay::fixed(Duration::ZERO),
        loss: Loss::NONE,
    };
}

/// What became of a message sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// It arrives once the clock reads this.
    Arrives(Duration),
    /// It never arrives.
    Lost,
}

/// One direction of a fake connection. What's sent is received in the order
/// it arrives (by the clock; sent order breaks ties), and only once the
/// clock reaches its arrival. Two links, or one per peer, make a network.
pub struct Link<T> {
    clock: ManualClock,
    rng: Rng,
    conditions: Conditions,
    /// (arrival, order sent) → message.
    in_flight: BTreeMap<(Duration, u64), T>,
    sent: u64,
}

impl<T> fmt::Debug for Link<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Link")
            .field("conditions", &self.conditions)
            .field("in_flight", &self.in_flight.len())
            .field("sent", &self.sent)
            .finish_non_exhaustive()
    }
}

impl<T> Link<T> {
    /// A link timed on `clock`, its delays and losses chosen by `seed`.
    #[must_use]
    pub fn new(clock: ManualClock, seed: Seed, conditions: Conditions) -> Link<T> {
        Link {
            clock,
            rng: seed.rng(),
            conditions,
            in_flight: BTreeMap::new(),
            sent: 0,
        }
    }

    /// Send `message`: it's lost, or arrives after this link's delay.
    pub fn send(&mut self, message: T) -> Sent {
        let order = self.sent;
        self.sent += 1;
        if self.rng.chance(self.conditions.loss.fraction()) {
            return Sent::Lost;
        }
        let arrives = self.clock.now() + self.conditions.delay.pick(&mut self.rng);
        self.in_flight.insert((arrives, order), message);
        Sent::Arrives(arrives)
    }

    /// The next message that has arrived by now, if any.
    pub fn receive(&mut self) -> Option<T> {
        let now = self.clock.now();
        let first = *self.in_flight.keys().next().filter(|(arrives, _)| *arrives <= now)?;
        self.in_flight.remove(&first)
    }

    /// Every message that has arrived by now, in order.
    pub fn receive_all(&mut self) -> Vec<T> {
        std::iter::from_fn(|| self.receive()).collect()
    }

    /// When the next message arrives, if one is on its way.
    #[must_use]
    pub fn next_arrival(&self) -> Option<Duration> {
        self.in_flight.keys().next().map(|(arrives, _)| *arrives)
    }

    /// Messages sent, not lost, and not yet received.
    #[must_use]
    pub fn in_flight(&self) -> usize {
        self.in_flight.len()
    }

    /// Change what the link does to what's sent from now on (a network
    /// that heals, or one that starts losing).
    pub fn set_conditions(&mut self, conditions: Conditions) {
        self.conditions = conditions;
    }
}
