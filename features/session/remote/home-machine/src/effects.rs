//! What the effects at home show of themselves (a spectrum, how far a
//! compressor pulls down), for their windows here.
//!
//! Asked for only while somebody looks: one question at a time for every
//! effect that's looked at, and the next once it's answered, so a slow line
//! slows it down by itself. What comes is shown with the sound it was read
//! from, as the meters are.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

/// By name, as the engine that plays the effect reads it.
pub type Feeds = Vec<(String, Vec<f64>)>;

/// The most effects home is asked about at once.
pub const MOST_LOOKED_AT: usize = 32;

/// [`Feeds`] on the way: as near as they can be drawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Packed(Vec<(String, Values)>);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum Values {
    /// A few, which may be written out as figures.
    Figures(Vec<f32>),
    /// A line or a table: of each value the upper half of what a `f32` has,
    /// which is the sign, the size and one part in 256. A quarter of a dB at
    /// the most, and whole numbers up to 256 as they are.
    Halves(Vec<u8>),
}

/// Up to so many values are figures.
const FIGURES: usize = 8;

impl Values {
    fn of(values: &[f64]) -> Values {
        if values.len() <= FIGURES {
            return Values::Figures(values.iter().map(|value| *value as f32).collect());
        }
        let half = |value: &f64| (((*value as f32).to_bits().saturating_add(1 << 15)) >> 16) as u16;
        Values::Halves(values.iter().flat_map(|value| half(value).to_le_bytes()).collect())
    }

    fn unpacked(self) -> Vec<f64> {
        match self {
            Values::Figures(values) => values.into_iter().map(f64::from).collect(),
            Values::Halves(halves) => {
                let value = |half: &[u8; 2]| f64::from(f32::from_bits(u32::from(u16::from_le_bytes(*half)) << 16));
                halves.as_chunks::<2>().0.iter().map(value).collect()
            }
        }
    }
}

impl Packed {
    #[must_use]
    pub fn of(feeds: &[(String, Vec<f64>)]) -> Packed {
        Packed(feeds.iter().map(|(name, values)| (name.clone(), Values::of(values))).collect())
    }

    #[must_use]
    pub fn unpacked(self) -> Feeds {
        self.0.into_iter().map(|(name, values)| (name, values.unpacked())).collect()
    }
}

/// What the effects asked about show at home's frame `clock`, by their slots:
/// none for one that shows nothing. One whose mix is just being changed isn't
/// in it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub clock: u64,
    pub effects: Vec<(u64, Option<Packed>)>,
}

/// Between one question and the next, at least; and nobody looks at an effect
/// any more once it hasn't been read for so long. Frames of this device: at
/// 48,000 a second a twentieth of one, and a quarter.
const EVERY: u64 = 2_400;
const LOOKED_AWAY: u64 = 12_000;
/// And after a question that wasn't answered: five seconds.
const TRIES_AGAIN: u64 = 240_000;

/// Readings waiting to be heard: three seconds of them.
const MOST_WAITING: usize = 64;

#[derive(Default)]
struct Look {
    /// When it was last looked at.
    at: u64,
    waiting: VecDeque<(u64, Option<Packed>)>,
    shown: Option<Feeds>,
}

/// The effects looked at here.
#[derive(Default)]
pub struct Looks {
    effects: BTreeMap<u64, Look>,
    asked: Asked,
}

#[derive(Default)]
enum Asked {
    #[default]
    Never,
    /// Then, and it hasn't answered.
    At(u64),
    Answered(u64),
    /// Then, and it doesn't say, as one that isn't up to date doesn't.
    InVain(u64),
}

impl Looks {
    /// Somebody looks at the effect of `slot` at `now`, by this device's
    /// clock: the slots to ask home about, when it's time to.
    pub fn look(&mut self, slot: u64, now: u64) -> Option<Vec<u64>> {
        self.effects.entry(slot).or_default().at = now;
        // A device that was opened again counts from nothing.
        let since = |at: u64, long: u64| now < at || now - at >= long;
        let asks = match self.asked {
            Asked::Never => true,
            Asked::At(_) => false,
            Asked::Answered(at) => since(at, EVERY),
            Asked::InVain(at) => since(at, TRIES_AGAIN),
        };
        asks.then(|| {
            self.asked = Asked::At(now);
            self.effects.retain(|_, look| look.at <= now && now - look.at < LOOKED_AWAY);
            self.effects.keys().copied().take(MOST_LOOKED_AT).collect()
        })
    }

    /// Home's answer; none when it doesn't give one.
    pub fn hear(&mut self, reading: Option<Reading>) {
        // One to a question from the last line: this one's is still to come.
        let Asked::At(at) = self.asked else { return };
        let Some(reading) = reading else {
            self.asked = Asked::InVain(at);
            return;
        };
        self.asked = Asked::Answered(at);
        for (slot, shown) in reading.effects {
            // Not looked at any more: it isn't in there.
            let Some(look) = self.effects.get_mut(&slot) else { continue };
            if look.waiting.len() == MOST_WAITING {
                look.waiting.pop_front();
            }
            look.waiting.push_back((reading.clock, shown));
        }
    }

    /// The line is new, and so may home be: it can be asked again.
    pub fn starts_again(&mut self) {
        self.asked = Asked::Never;
    }

    /// What the effect of `slot` shows when home's frame `heard` is; what it
    /// said last when nothing is heard, for then it's silent there.
    pub fn shown(&mut self, slot: u64, heard: Option<u64>) -> Option<Feeds> {
        let look = self.effects.get_mut(&slot)?;
        let mut last = None;
        while let Some((_, shown)) = look.waiting.pop_front_if(|(clock, _)| heard.is_none_or(|heard| *clock <= heard)) {
            last = Some(shown);
        }
        if let Some(shown) = last {
            look.shown = shown.map(Packed::unpacked);
        }
        look.shown.clone()
    }
}
