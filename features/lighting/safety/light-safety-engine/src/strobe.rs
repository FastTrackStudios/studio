//! A shutter that strobes, under a ceiling: slowed where its fixture type
//! says how fast it goes, else held open and its light strobed by the dimmer.
//! Every flash a fixture makes, by either, counts towards its ceiling.
//!
//! Lights strobed by their dimmers flash on one beat ([`Beat`]), as fast as
//! the fastest asks and the ceiling lets: a slower one takes every second or
//! third of its flashes, so together they flash no more often than one.

use crate::FLASH_MEMORY;

/// The slowest and fastest a strobe channel is taken to go, flashes a second,
/// where nobody says (`light_fixture::Shutter` draws it so).
const GUESSED_HZ: (f32, f32) = (1.0, 25.0);

/// A fixture's shutter, in the values it's sent (0 to 1).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shutter {
    /// Where it's open.
    pub open: f32,
    /// Where it strobes. Empty: anywhere but where it's open, or at 0.
    pub speeds: Vec<Speed>,
    /// Its light can be strobed without it, by a dimmer or its emitters.
    pub dims: bool,
}

/// How fast a shutter strobes over a range of what it's sent.
#[derive(Debug, Clone, PartialEq)]
pub struct Speed {
    /// The range's ends, and flashes a second there.
    from: (f32, f32),
    to: (f32, f32),
    /// By flashes a second, the value of the fastest it goes at or under
    /// them. Empty: nobody knows.
    slowed: Vec<Option<(f32, f32)>>,
}

impl Speed {
    /// A range whose speed is known: what each of its bytes is sent as, with
    /// the flashes a second it makes. `None` for no byte.
    #[must_use]
    pub fn known(steps: &[(f32, f32)]) -> Option<Speed> {
        let slowed = (0..=FLASH_MEMORY)
            .map(|most| {
                #[expect(clippy::cast_precision_loss, reason = "a few flashes a second")]
                let most = most as f32;
                let under = steps.iter().filter(|(_, hz)| *hz > 0.0 && *hz <= most);
                under.copied().max_by(|a, b| a.1.total_cmp(&b.1))
            })
            .collect();
        Some(Speed {
            from: *steps.first()?,
            to: *steps.last()?,
            slowed,
        })
    }

    /// A range that strobes, nobody says how fast.
    #[must_use]
    pub const fn guessed(from: f32, to: f32, falling: bool) -> Speed {
        let (slow, fast) = GUESSED_HZ;
        let (at_from, at_to) = if falling { (fast, slow) } else { (slow, fast) };
        Speed {
            from: (from, at_from),
            to: (to, at_to),
            slowed: Vec::new(),
        }
    }

    /// Flashes a second at `value`; `None` outside the range (half a byte
    /// past its ends is in it).
    fn hz(&self, value: f32) -> Option<f32> {
        const SLACK: f32 = 0.5 / 255.0;
        let ((from, slow), (to, fast)) = (self.from, self.to);
        if value < from.min(to) - SLACK || value > from.max(to) + SLACK {
            return None;
        }
        let along = if (to - from).abs() > f32::EPSILON {
            ((value - from) / (to - from)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Some((fast - slow).mul_add(along, slow))
    }
}

/// What a frame asks of a shutter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Asked {
    /// Open, or closed.
    Still,
    /// Something its chart doesn't call a strobe, nor where it's open.
    Other,
    Strobe {
        value: f32,
        hz: f32,
        /// Which of its [`Speed`]s, when that one's is known.
        speed: Option<usize>,
    },
}

impl Shutter {
    #[expect(clippy::float_cmp, reason = "what it rests at, passed through")]
    pub(crate) fn asked(&self, value: f32) -> Asked {
        if value == 0.0 || value == self.open {
            return Asked::Still;
        }
        if self.speeds.is_empty() {
            let (slow, fast) = GUESSED_HZ;
            let hz = (fast - slow).mul_add(value.clamp(0.0, 1.0), slow);
            return Asked::Strobe { value, hz, speed: None };
        }
        let at = self.speeds.iter().enumerate();
        at.filter_map(|(i, speed)| Some((i, speed, speed.hz(value)?)))
            .map(|(i, speed, hz)| Asked::Strobe {
                value,
                hz,
                speed: (!speed.slowed.is_empty()).then_some(i),
            })
            .next()
            .unwrap_or(Asked::Other)
    }

    /// What a strobe at `value` is sent to make at most `most` flashes a
    /// second, and how many it makes; `None` when it can't.
    pub(crate) fn under(&self, asked: Asked, most: usize) -> Option<(f32, f32)> {
        let Asked::Strobe {
            value,
            hz,
            speed: Some(speed),
        } = asked
        else {
            return None;
        };
        #[expect(clippy::cast_precision_loss, reason = "a few flashes a second")]
        if hz <= most as f32 {
            return Some((value, hz));
        }
        self.speeds.get(speed)?.slowed.get(most).copied().flatten()
    }
}

/// When the last flashes were, seconds on the state's clock.
#[derive(Debug, Clone)]
pub(crate) struct Flashes {
    times: [f64; FLASH_MEMORY],
    pub(crate) next: usize,
}

impl Flashes {
    pub(crate) const NONE: Flashes = Flashes {
        times: [f64::NEG_INFINITY; FLASH_MEMORY],
        next: 0,
    };

    pub(crate) const fn add(&mut self, now: f64) {
        self.times[self.next] = now;
        self.next = (self.next + 1) % FLASH_MEMORY;
    }

    /// The last one goes on now, if it's since `since`; else this is one.
    pub(crate) fn goes_on(&mut self, since: f64, now: f64) {
        let last = (self.next + FLASH_MEMORY - 1) % FLASH_MEMORY;
        if self.times[last] > since && self.times[last] <= now {
            self.times[last] = now;
        } else {
            self.add(now);
        }
    }

    /// How many since `since` (exclusive).
    pub(crate) fn since(&self, since: f64, now: f64) -> usize {
        // One after `now` was in a frame taken back.
        self.times.iter().filter(|t| **t > since && **t <= now).count()
    }
}

/// The beat the lights strobed by their dimmers flash on.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Beat {
    /// Flashes since the strobes began; `None` with none.
    pub(crate) at: Option<f64>,
    /// Flashes a second.
    hz: f32,
}

impl Beat {
    /// On `seconds`, the fastest of its strobes at `hz`; 0: there's none. The
    /// first frame of a strobe is lit.
    pub(crate) fn go_on(&mut self, hz: f32, seconds: f32) {
        self.hz = hz;
        self.at = (hz > 0.0).then(|| self.at.map_or(0.0, |at| f64::from(hz).mul_add(f64::from(seconds), at)));
    }

    /// Whether a strobe of `hz` is lit now: on the beat's first half, at
    /// every one, or every second or third.
    pub(crate) fn lit(&self, hz: f32) -> bool {
        let Some(at) = self.at else { return true };
        if hz <= 0.0 {
            return true;
        }
        let every = f64::from((self.hz / hz - 0.001).ceil().max(1.0));
        // A clock's rounding, at a flash.
        let at = at + 1e-6;
        at.floor() % every < 0.5 && at.fract() < 0.5
    }
}
