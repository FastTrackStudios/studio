//! What a shutter byte does, read from the fixture's own chart.
//!
//! "Zero is open" is true of a par's strobe channel and false of a
//! mover's shutter: the Mini Gobo's channel 7 is closed at 0-7, open at
//! 8-15, strobing at 16-131 and open again at 248-255. Anything that
//! shows a frame (the stage preview, a frame readout) has to ask the
//! fixture's ranges rather than assume, or a mover resting open draws as
//! a strobe and one resting closed draws lit.

use crate::attribute::{Function, Known};
use crate::document::{FixtureType, Range};
use crate::expand;

/// What a shutter does at one byte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shutter {
    Open,
    Closed,
    /// Flashing (a strobe, a pulse, a random strobe), `rate` from 0 at its
    /// range's slowest to 1 at its fastest.
    Strobe {
        rate: f32,
    },
}

impl Shutter {
    /// What a byte means on a channel whose chart nobody wrote down: zero
    /// open, anything above it strobing faster as it rises (a par's
    /// strobe channel, the common case).
    #[must_use]
    pub fn unknown_chart(byte: u8) -> Self {
        if byte == 0 {
            Self::Open
        } else {
            Self::Strobe {
                rate: f32::from(byte) / 255.0,
            }
        }
    }

    /// Whether light gets out at `elapsed_secs`: open always, closed
    /// never, a strobe on a square wave from 1 Hz (slowest) to 25 Hz.
    #[must_use]
    pub fn lit_at(self, elapsed_secs: f32) -> bool {
        match self {
            Self::Open => true,
            Self::Closed => false,
            Self::Strobe { rate } => (elapsed_secs * rate.clamp(0.0, 1.0).mul_add(24.0, 1.0)).fract() < 0.5,
        }
    }
}

/// How one range of a shutter channel behaves.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Open,
    Closed,
    /// Flashing; `true` when the chart says it runs fast to slow.
    Strobe {
        falling: bool,
    },
}

/// A range's meaning, in the manual's words, as a shutter behaviour.
/// `None` for words that say none of the three.
fn kind_of(meaning: &str) -> Option<Kind> {
    let m = meaning.to_lowercase();
    let says = |w: &str| m.contains(w);
    if says("no strobe") || says("strobe off") {
        return Some(Kind::Open);
    }
    if says("strobe") || says("pulse") || says("random") {
        return Some(Kind::Strobe {
            falling: says("fast to slow") || says("fast-slow") || says("fast>slow"),
        });
    }
    if says("closed") || says("blackout") || m.trim() == "off" {
        return Some(Kind::Closed);
    }
    says("open").then_some(Kind::Open)
}

/// A shutter channel's chart: each written range and what it does.
#[derive(Debug, Clone, PartialEq)]
pub struct ShutterChart {
    ranges: Vec<(u8, u8, Kind)>,
}

impl ShutterChart {
    /// A chart from a channel's ranges, or `None` when the ranges never
    /// say where the shutter is open: then nothing here knows better than
    /// [`Shutter::unknown_chart`].
    #[must_use]
    pub fn from_ranges(ranges: &[Range]) -> Option<Self> {
        let ranges: Vec<(u8, u8, Kind)> = ranges.iter().filter_map(|r| Some((r.from, r.to, kind_of(&r.meaning)?))).collect();
        ranges.iter().any(|(_, _, k)| *k == Kind::Open).then_some(Self { ranges })
    }

    /// What `byte` does. A byte the chart leaves out reads as the chart
    /// nobody wrote ([`Shutter::unknown_chart`]).
    #[must_use]
    pub fn at(&self, byte: u8) -> Shutter {
        let Some((from, to, kind)) = self.ranges.iter().find(|(from, to, _)| (*from..=*to).contains(&byte)) else {
            return Shutter::unknown_chart(byte);
        };
        match kind {
            Kind::Open => Shutter::Open,
            Kind::Closed => Shutter::Closed,
            Kind::Strobe { falling } => {
                let span = f32::from(to.saturating_sub(*from)).max(1.0);
                let along = f32::from(byte.saturating_sub(*from)) / span;
                Shutter::Strobe {
                    rate: if *falling { 1.0 - along } else { along },
                }
            }
        }
    }
}

impl FixtureType {
    /// The chart of this type's shutter (or strobe) channel in one of its
    /// modes, when the document says where it is open.
    #[must_use]
    pub fn shutter(&self, mode: &str) -> Option<ShutterChart> {
        let (resolved, _) = expand::mode(mode, &self.modes);
        resolved
            .iter()
            .find(|c| matches!(c.function, Function::Known(Known::Strobe | Known::Shutter)))
            .and_then(|c| ShutterChart::from_ranges(&c.ranges))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ty30() -> FixtureType {
        let text = std::fs::read_to_string(lighting_data::root().join("data/fixtures/mini-gobo-moving-head-ty30.json"))
            .expect("the TY30 document");
        serde_json::from_str(&text).expect("it parses")
    }

    #[test]
    fn the_mini_gobo_shutter_reads_its_own_ranges() {
        let chart = ty30().shutter("11ch").expect("the TY30 charts its shutter");
        assert_eq!(chart.at(0), Shutter::Closed, "0-7 is closed, not open");
        assert_eq!(chart.at(7), Shutter::Closed);
        assert_eq!(chart.at(10), Shutter::Open);
        assert_eq!(chart.at(255), Shutter::Open, "248-255 is open, not the fastest strobe");
        assert_eq!(chart.at(135), Shutter::Open);
        assert_eq!(chart.at(16), Shutter::Strobe { rate: 0.0 });
        assert_eq!(chart.at(131), Shutter::Strobe { rate: 1.0 });
        assert!(matches!(chart.at(160), Shutter::Strobe { .. }), "a pulse flashes");
        assert!(matches!(chart.at(244), Shutter::Strobe { .. }), "a random strobe flashes");
        assert_eq!(ty30().shutter("9ch"), Some(chart), "the 9ch mode's shutter is the same chart");
    }

    #[test]
    fn a_chart_that_never_says_open_is_no_chart() {
        let r = |from: u8, to: u8, meaning: &str| -> Range {
            serde_json::from_value(serde_json::json!({"from": from, "to": to, "meaning": meaning})).expect("a range")
        };
        assert_eq!(ShutterChart::from_ranges(&[r(0, 255, "Strobe 0-100%; exact ranges unknown")]), None);
        let par = ShutterChart::from_ranges(&[r(0, 3, "No strobe"), r(4, 255, "Synchronous strobe, slow to fast (1-20 Hz)")]).unwrap();
        assert_eq!(par.at(0), Shutter::Open);
        assert_eq!(par.at(255), Shutter::Strobe { rate: 1.0 });
        let falling = ShutterChart::from_ranges(&[r(0, 9, "open"), r(10, 255, "strobe fast to slow")]).unwrap();
        assert_eq!(falling.at(10), Shutter::Strobe { rate: 1.0 });
    }

    #[test]
    fn an_unknown_chart_is_open_at_zero_and_strobes_above() {
        assert_eq!(Shutter::unknown_chart(0), Shutter::Open);
        assert!(matches!(Shutter::unknown_chart(1), Shutter::Strobe { .. }));
        assert!(Shutter::Open.lit_at(0.3) && !Shutter::Closed.lit_at(0.3));
        let fast = Shutter::Strobe { rate: 1.0 };
        assert!(fast.lit_at(0.0) && !fast.lit_at(0.03), "25 Hz: lit for the first 20 ms of each 40");
    }
}
