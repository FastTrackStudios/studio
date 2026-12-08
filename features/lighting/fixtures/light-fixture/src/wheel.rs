//! Colour and gobo wheels, read out of a channel's value ranges.
//!
//! A wheel mover's colour channel is not a mixing channel — it is a
//! list of discrete slots, and a cue asking for "deep blue" has to land
//! on the byte that puts the blue gel in front of the lamp rather than
//! on the split between blue and yellow. The slot table is what makes
//! that possible, and it is already written down: the document's `Color`
//! channel has a range per slot with the manual's own name in it.
//!
//! ```text
//! {"from": 16, "to": 31, "meaning": "red"}
//! {"from": 32, "to": 47, "meaning": "pale blue / cyan"}
//! ```
//!
//! So the table is derived, not authored a second time. The byte is the
//! **centre** of the range, because the edges of a wheel slot are where
//! the split colours live.
//!
//! Ported from `tools/make_gdtf.py`'s `NAMED_COLORS` / `named_color`,
//! and it must agree with it for the same reason [`crate::attribute`]
//! must.

use crate::attribute::{Function, Known, resolve};
use crate::document::{FixtureType, Range};
use crate::expand;

/// One position of a colour wheel.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    /// The manual's name for it.
    pub name: String,
    /// The byte that lands in the middle of this slot.
    pub byte: u8,
    /// The colour name its xy was read by (`magenta` for "pink / magenta").
    pub colour: String,
    /// Approximate CIE xy. Nobody has measured these wheels; these are
    /// the textbook chromaticities of the named colours, which is good
    /// enough to pick the right slot for a preset and nothing more.
    pub xy: (f32, f32),
}

/// Textbook CIE xy for the colours a wheel is described with. Longest
/// name first when matching, so `light blue` beats `blue` and
/// `warm white` beats `white`.
const NAMED: &[(&str, (f32, f32))] = &[
    ("open", (0.3127, 0.3290)),
    ("white", (0.3127, 0.3290)),
    ("warm white", (0.4500, 0.4100)),
    ("cool white", (0.2900, 0.3000)),
    ("red", (0.6394, 0.3302)),
    ("yellow", (0.4500, 0.5108)),
    ("green", (0.3000, 0.6000)),
    ("magenta", (0.3900, 0.1899)),
    ("blue", (0.1481, 0.0603)),
    ("light blue", (0.2000, 0.2500)),
    ("pale blue", (0.2000, 0.2500)),
    ("dark blue", (0.1481, 0.0603)),
    // A stage orange, as the show's colours are written (1, 0.5, 0,
    // #ff8000): the spectral orange's (0.6025, 0.3832) reads nearly red on
    // a screen and in the show's colour space, so Amber matched a wheel's
    // yellow over its orange (#1149); at (1, 0.35, 0) Gold, between the
    // two, still took the yellow gel, which reads olive in haze (the
    // recital pilots). Straw stays yellow, Deep Amber orange.
    ("orange", (0.4767, 0.4597)),
    ("cyan", (0.2419, 0.3705)),
    ("pink", (0.4100, 0.2600)),
    ("purple", (0.2700, 0.1200)),
    ("violet", (0.2200, 0.0900)),
    ("uv", (0.1800, 0.0500)),
    ("amber", (0.5752, 0.4242)),
    ("lime", (0.4400, 0.5500)),
    ("turquoise", (0.2000, 0.4000)),
    ("teal", (0.2000, 0.4000)),
    ("rose", (0.4500, 0.2800)),
    ("lavender", (0.3000, 0.2000)),
    ("salmon", (0.5000, 0.3400)),
    ("gold", (0.5000, 0.4500)),
    ("peach", (0.4500, 0.3800)),
    ("sky", (0.2300, 0.2700)),
];

/// Words that mean a range is *not* a slot.
///
/// Above the slot ranges a wheel channel usually carries split colours
/// and then continuous rotation. Those are real behaviours and they are
/// not positions: a cue that landed on one would put the wheel between
/// two gels, or spinning.
const NOT_A_SLOT: &[&str] = &[
    "rotat",
    "scroll",
    "spin",
    "split",
    "rainbow",
    "flow",
    "auto",
    "sound",
    "reset",
    "macro",
    "index",
    "continuous",
    "半",
    "cw",
    "ccw",
];

/// The textbook CIE xy of the colour a wheel slot's name names (`"Red"`,
/// `"pale blue / cyan"`), if it names one: what a resolved type's
/// `fixture::WheelSlot`, which keeps only the name and byte, is snapped by.
#[must_use]
pub fn named_colour(name: &str) -> Option<(f32, f32)> {
    named(name).map(|(_, xy)| xy)
}

/// The colour named in a range's prose, if any. The longest known name
/// found wins, so `pale blue / cyan` is pale blue rather than blue.
fn named(meaning: &str) -> Option<(&'static str, (f32, f32))> {
    let text = meaning.to_ascii_lowercase();
    let mut best: Option<(&'static str, (f32, f32))> = None;
    for (name, xy) in NAMED {
        if !text.contains(name) {
            continue;
        }
        if best.is_none_or(|(existing, _)| name.len() > existing.len()) {
            best = Some((*name, *xy));
        }
    }
    best
}

/// Whether a range describes a position rather than a movement.
fn is_slot(range: &Range) -> bool {
    let text = range.meaning.to_ascii_lowercase();
    !NOT_A_SLOT.iter().any(|word| text.contains(word))
}

/// The slot table of a wheel channel's ranges. A range someone measured
/// is the colour they saw, named as they named it; the others are the
/// manual's words.
fn slots_of(ranges: &[Range]) -> Vec<Slot> {
    ranges
        .iter()
        .filter(|range| is_slot(range))
        .filter_map(|range| {
            if let Some(measured) = &range.measured {
                let seen = measured.seen.trim();
                let (colour, xy) = match (measured.xy, named(seen)) {
                    (Some(xy), named) => (named.map_or(seen, |(n, _)| n), xy),
                    (None, Some((n, xy))) => (n, xy),
                    (None, None) => return None,
                };
                return Some(Slot {
                    name: seen.to_owned(),
                    byte: range.centre(),
                    colour: colour.to_owned(),
                    xy,
                });
            }
            let (name, xy) = named(&range.meaning)?;
            Some(Slot {
                // The manual's own words, trimmed of the alias half:
                // the sheet should say "pale blue", not "pale blue /
                // cyan", and never the textbook name if the manual gave
                // a better one.
                name: range
                    .meaning
                    .split('/')
                    .next()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(name)
                    .to_owned(),
                byte: range.centre(),
                colour: name.to_owned(),
                xy,
            })
        })
        .collect()
}

impl FixtureType {
    /// This type's colour wheel in one of its modes, if it has one.
    ///
    /// Empty for a mixing fixture, which has no wheel, and for a wheel
    /// whose ranges nobody has written down yet — the second is a gap in
    /// the research and shows up as a mover that cannot be given a
    /// colour, which is exactly what it is.
    #[must_use]
    pub fn color_wheel(&self, mode: &str) -> Vec<Slot> {
        self.wheel_of(mode, Known::ColorWheel)
    }

    /// This type's gobo wheel in one of its modes. Slot names only —
    /// the `xy` on each is meaningless for a gobo and is the open-white
    /// point.
    #[must_use]
    pub fn gobo_wheel(&self, mode: &str) -> Vec<Slot> {
        self.wheel_of(mode, Known::Gobo)
    }

    /// Whether every slot of this type's colour wheel in `mode` has been
    /// measured on a real fixture (`Range::measured`). Until then a
    /// wheel the document marks `color_order_guess` stays a guess.
    #[must_use]
    pub fn color_wheel_measured(&self, mode: &str) -> bool {
        let (resolved, _) = expand::mode(mode, &self.modes);
        resolved
            .iter()
            .find(|channel| channel.function == Function::Known(Known::ColorWheel))
            .is_some_and(|channel| {
                let slots: Vec<&Range> = channel
                    .ranges
                    .iter()
                    .filter(|r| is_slot(r) && (r.measured.is_some() || named(&r.meaning).is_some()))
                    .collect();
                !slots.is_empty() && slots.iter().all(|r| r.measured.is_some())
            })
    }

    fn wheel_of(&self, mode: &str, wanted: Known) -> Vec<Slot> {
        let (resolved, _) = expand::mode(mode, &self.modes);
        resolved
            .iter()
            .find(|channel| channel.function == Function::Known(wanted))
            .map(|channel| slots_of(&channel.ranges))
            .unwrap_or_default()
    }

    /// The emitter letters this type mixes with — `["R", "G", "B",
    /// "W"]` — for the colour solve.
    #[must_use]
    pub fn emitters(&self) -> Vec<Known> {
        self.optics
            .as_ref()
            .map(|optics| {
                optics
                    .emitters
                    .iter()
                    .filter_map(|letter| {
                        crate::attribute::letter(letter).or_else(|| match resolve(letter) {
                            Function::Known(known) => Some(known),
                            Function::Unknown(_) => None,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::named;
    use crate::document::FixtureType;

    fn ty30() -> FixtureType {
        let text = std::fs::read_to_string(lighting_data::root().join("data/fixtures/mini-gobo-moving-head-ty30.json"))
            .expect("the TY-30 document ships with the repo");
        serde_json::from_str(&text).expect("it parses")
    }

    /// r[verify color.mix-or-wheel] - the wheel table comes from the chart
    #[test]
    fn a_wheels_slots_are_read_out_of_its_ranges() {
        // The TY-30's colour wheel steps eight colours in ranges of 16,
        // and `data/fixtures/README.md` records that the old
        // hand-written table had both the step size and the order
        // wrong. This is the fix, and the document is the authority.
        let slots = ty30().color_wheel("9ch");
        let names: Vec<&str> = slots.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            ["white", "red", "pale blue", "orange", "blue", "yellow", "green", "pink"],
            "the manual's order, not a guess"
        );
        // Ranges of sixteen, so the centres are 7, 23, 39…
        assert_eq!(slots.first().map(|s| s.byte), Some(7));
        assert_eq!(slots.get(1).map(|s| s.byte), Some(23));
    }

    /// A measured slot is what the lamp showed, not what the manual says;
    /// and a wheel stops being a guess once every slot is measured.
    #[test]
    fn a_measured_slot_overrides_the_manuals_word() {
        let mut doc = ty30();
        assert!(!doc.color_wheel_measured("11ch"));
        fn ranges(doc: &mut FixtureType, f: &mut dyn FnMut(&mut crate::document::Range)) {
            for mode in doc.modes.values_mut() {
                for channel in &mut mode.channels {
                    if channel.attribute == "Color" {
                        channel.ranges.iter_mut().for_each(&mut *f);
                    }
                }
            }
        }
        ranges(&mut doc, &mut |r| {
            if r.from == 80 {
                r.measured = Some(serde_json::from_str(r#"{"seen": "purple", "on": "2026-12-08"}"#).unwrap());
            }
        });
        let yellow_byte = doc.color_wheel("11ch").into_iter().find(|s| s.byte == 87).unwrap();
        assert_eq!((yellow_byte.name.as_str(), yellow_byte.colour.as_str()), ("purple", "purple"));
        assert_eq!(yellow_byte.xy, named("purple").unwrap().1);
        assert!(!doc.color_wheel_measured("11ch"), "one slot measured is not the wheel");
        ranges(&mut doc, &mut |r| {
            if r.from < 128 && r.measured.is_none() {
                r.measured = Some(serde_json::from_str(r#"{"seen": "white", "xy": [0.31, 0.33]}"#).unwrap());
            }
        });
        assert!(doc.color_wheel_measured("11ch"));
        assert_eq!(doc.color_wheel("11ch").len(), 8);
    }

    #[test]
    fn rotation_is_not_a_slot() {
        // Above 128 the same channel carries split colours and then
        // continuous rotation. A cue landing there puts the wheel
        // between two gels or spinning, which is not a colour.
        let slots = ty30().color_wheel("9ch");
        assert_eq!(slots.len(), 8, "eight positions, not the whole channel");
        assert!(slots.iter().all(|s| s.byte < 128), "{slots:?}");
    }

    #[test]
    fn a_mixing_fixture_has_no_wheel() {
        let doc: FixtureType = serde_json::from_str(
            r#"{"console_name": "Par", "modes": {"4ch": [
                 {"channel": 1, "attribute": "Dimmer"},
                 {"channel": 2, "attribute": "Red"},
                 {"channel": 3, "attribute": "Green"},
                 {"channel": 4, "attribute": "Blue"}]}}"#,
        )
        .unwrap();
        assert!(doc.color_wheel("4ch").is_empty());
    }

    #[test]
    fn the_longest_colour_name_in_the_prose_wins() {
        // `pale blue / cyan` is pale blue, not blue; `warm white` is not
        // white. Getting this backwards puts a cue on the wrong gel.
        assert_eq!(named("pale blue / cyan").map(|(n, _)| n), Some("pale blue"));
        assert_eq!(named("Warm White").map(|(n, _)| n), Some("warm white"));
        assert_eq!(named("Deep Red").map(|(n, _)| n), Some("red"));
        assert_eq!(named("gobo 3"), None);
    }
}
