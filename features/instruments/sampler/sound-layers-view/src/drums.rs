//! The drums people know, and where each stands.

use sound_layers::{Cut, Hit, Instrument, Part, PartId};

/// How a drum looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Look {
    Skin,
    Metal,
    Pad,
}

pub(crate) struct Drum {
    pub name: &'static str,
    /// The key that plays it: General MIDI's.
    pub note: u8,
    /// Its colour, in degrees. It goes with pitch: a kick is warm, the hats
    /// are cool.
    pub hue: f64,
    /// Its middle and its radius, on a stage [`WIDTH`] by [`HEIGHT`].
    pub at: [f64; 3],
    pub look: Look,
    /// What sound libraries call its kind, in small letters, the nearest
    /// first.
    pub kinds: &'static [&'static str],
}

pub(crate) const WIDTH: f64 = 210.0;
pub(crate) const HEIGHT: f64 = 90.0;

/// In the order they're drawn: the ones in front last.
#[rustfmt::skip]
pub(crate) const DRUMS: [Drum; 14] = {
    use Look::{Metal, Pad, Skin};
    [
        Drum { name: "Crash L", note: 49, hue: 262.0, at: [47.0, 20.0, 17.5], look: Metal, kinds: &["crash left", "crash"] },
        Drum { name: "Splash", note: 55, hue: 283.0, at: [73.0, 12.0, 8.6], look: Metal, kinds: &["splash"] },
        Drum { name: "Crash R", note: 57, hue: 248.0, at: [138.0, 19.0, 18.0], look: Metal, kinds: &["crash right", "crash"] },
        Drum { name: "Ride", note: 51, hue: 226.0, at: [171.0, 26.0, 19.5], look: Metal, kinds: &["ride"] },
        Drum { name: "China", note: 52, hue: 272.0, at: [198.0, 49.0, 12.0], look: Metal, kinds: &["china"] },
        Drum { name: "Hi-hat", note: 42, hue: 322.0, at: [22.0, 46.0, 14.5], look: Metal, kinds: &["hat"] },
        Drum { name: "Kick", note: 36, hue: 44.0, at: [98.0, 62.0, 21.5], look: Skin, kinds: &["kick"] },
        Drum { name: "Tom 1", note: 48, hue: 142.0, at: [81.0, 31.0, 12.2], look: Skin, kinds: &["rack tom 1", "tom"] },
        Drum { name: "Tom 2", note: 45, hue: 118.0, at: [111.0, 30.0, 13.2], look: Skin, kinds: &["rack tom 2", "tom"] },
        Drum { name: "Floor 1", note: 43, hue: 92.0, at: [138.5, 61.0, 16.8], look: Skin, kinds: &["floor tom 1", "tom"] },
        Drum { name: "Floor 2", note: 41, hue: 70.0, at: [174.0, 66.5, 18.3], look: Skin, kinds: &["floor tom 2", "tom"] },
        Drum { name: "Snare", note: 38, hue: 190.0, at: [55.5, 62.5, 16.6], look: Skin, kinds: &["snare"] },
        Drum { name: "Clap", note: 39, hue: 344.0, at: [14.0, 79.0, 7.5], look: Pad, kinds: &["clap", "oneshot", "effect"] },
        Drum { name: "Cowbell", note: 56, hue: 10.0, at: [32.0, 80.0, 7.5], look: Pad, kinds: &["bell"] },
    ]
};

impl Drum {
    /// It as a part with no sounds yet.
    pub(crate) fn part(&self) -> Part {
        Part {
            name: self.name.into(),
            hits: vec![Hit {
                name: "Hit".into(),
                low_key: self.note,
                high_key: self.note,
                // A closed hat ends what the open one still sounds.
                cut: if self.name == "Hi-hat" { Cut::Ringing } else { Cut::Nothing },
            }],
            ..Part::default()
        }
    }
}

/// The drum `part` is: the one with its name, else the one with its key.
fn drum_of(part: &Part) -> Option<usize> {
    let named = DRUMS.iter().position(|drum| drum.name.eq_ignore_ascii_case(part.name.trim()));
    named.or_else(|| {
        let key = part.hits.first()?.low_key;
        DRUMS.iter().position(|drum| drum.note == key)
    })
}

/// What libraries call the kind of drum `part` is; none for a drum nobody
/// knows.
pub(crate) fn kinds_of(part: &Part) -> &'static [&'static str] {
    drum_of(part).map_or(&[], |at| DRUMS[at].kinds)
}

/// The drums the kit doesn't have yet.
pub(crate) fn missing(kit: &Instrument) -> impl Iterator<Item = &'static Drum> {
    let there: Vec<usize> = kit.parts.iter().filter_map(drum_of).collect();
    DRUMS
        .iter()
        .enumerate()
        .filter(move |(at, _)| !there.contains(at))
        .map(|(_, drum)| drum)
}

/// Where a part of a kit stands and how it looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Place {
    pub part: PartId,
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    pub hue: f64,
    pub look: Look,
}

/// Rows of pads under the stage, for what has no place on it.
const PADS_A_ROW: usize = 11;
const ROW: f64 = 18.0;

/// Each part's place, those in front last, and how high the stage is with
/// all of them on it.
pub(crate) fn places(kit: &Instrument) -> (Vec<Place>, f64) {
    let mut taken = [false; DRUMS.len()];
    let mut others = 0;
    let mut placed: Vec<(usize, Place)> = Vec::new();
    for part in &kit.parts {
        let drum = drum_of(part);
        match drum.filter(|at| !std::mem::replace(&mut taken[*at], true)) {
            Some(at) => {
                let Drum {
                    hue,
                    look,
                    at: [x, y, radius],
                    ..
                } = DRUMS[at];
                placed.push((
                    at,
                    Place {
                        part: part.id,
                        x,
                        y,
                        radius,
                        hue,
                        look,
                    },
                ));
            }
            None => {
                let (row, column) = (others / PADS_A_ROW, others % PADS_A_ROW);
                let place = Place {
                    part: part.id,
                    x: 14.0 + ROW * column as f64,
                    y: HEIGHT + ROW * (row as f64 + 0.5),
                    radius: 7.5,
                    // A second snare is a snare's colour; the rest go round.
                    hue: drum.map_or((others as f64 * 47.0 + 20.0) % 360.0, |at| DRUMS[at].hue),
                    look: Look::Pad,
                };
                placed.push((DRUMS.len() + others, place));
                others += 1;
            }
        }
    }
    placed.sort_by_key(|(order, _)| *order);
    let rows = others.div_ceil(PADS_A_ROW);
    (placed.into_iter().map(|(_, place)| place).collect(), HEIGHT + ROW * rows as f64)
}
