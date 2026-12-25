//! A chord as MusicXML's `<harmony>` says one: a root, a kind, the degrees
//! that differ from the kind, and a bass.

use chord_chart::Key;
use chord_chart::chord::{Chord, ChordDegree, ChordFamily, ChordQuality, ExtensionQuality, SuspendedType};
use chord_chart::primitives::RootNotation;
use spelling::Spelling;

/// What a degree does to the chord's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Change {
    Add,
    Alter,
    Subtract,
}

impl Change {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Change::Add => "add",
            Change::Alter => "alter",
            Change::Subtract => "subtract",
        }
    }
}

/// One degree that differs from the kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Degree {
    pub value: u8,
    pub alter: i8,
    pub change: Change,
}

/// A chord symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Harmony {
    pub root: Spelling,
    pub kind: &'static str,
    /// How the kind is written after the root (`m7`), without the degrees.
    pub text: String,
    pub degrees: Vec<Degree>,
    pub bass: Option<Spelling>,
    /// The bass is written under the chord, not after it.
    pub bass_below: bool,
}

fn spelt(root: &RootNotation, key: Option<&Key>) -> Option<Spelling> {
    Spelling::parse(&root.resolve(key)?.name)
}

impl Harmony {
    /// `chord` in `key`: a number or numeral is written by the letter it is
    /// there. None when it has no letter (a number with no key).
    pub(crate) fn of(chord: &Chord, key: Option<&Key>) -> Option<Harmony> {
        let root = spelt(&chord.root, key)?;
        let kind = kind_of(chord);
        Some(Harmony {
            root,
            kind: kind.name,
            text: if kind.name == "half-diminished" {
                "m7b5".to_owned()
            } else {
                text_of(chord)
            },
            degrees: degrees_of(chord, &kind),
            bass: chord.bass.as_ref().and_then(|bass| spelt(bass, key)),
            bass_below: chord.bass_vertical,
        })
    }
}

/// A MusicXML kind, and what is in it already.
struct Kind {
    name: &'static str,
    /// Its highest natural extension: 7, 9, 11 or 13; 5 for a triad.
    top: u8,
    /// Whether a sixth is in it.
    sixth: bool,
    /// The seventh it leaves out that the chord has: a suspended seventh is a
    /// suspended triad with one added. An added degree's alteration is from a
    /// dominant's, so a minor seventh is 0 and a major one 1.
    seventh: Option<i8>,
    fifth: i8,
}

fn has_flat_five(chord: &Chord) -> bool {
    chord
        .alterations
        .iter()
        .any(|alteration| alteration.degree == ChordDegree::Fifth && alter(5, alteration.interval.semitones()) == -1)
}

fn kind_of(chord: &Chord) -> Kind {
    use ChordFamily as F;
    use ChordQuality as Q;
    let natural = |extension: &Option<ExtensionQuality>| matches!(extension, Some(ExtensionQuality::Natural));
    let extensions = &chord.extensions;
    let top = if natural(&extensions.thirteenth) {
        13
    } else if natural(&extensions.eleventh) {
        11
    } else if natural(&extensions.ninth) {
        9
    } else {
        7
    };
    let flat_five = has_flat_five(chord);
    let triad = |name, fifth| Kind {
        name,
        top: 5,
        sixth: false,
        seventh: None,
        fifth,
    };
    let pick = |names: [&'static str; 4]| Kind {
        name: names[usize::from(top - 7) / 2],
        top,
        sixth: false,
        seventh: None,
        fifth: 0,
    };
    let sixth = chord.additions.contains(&ChordDegree::Sixth) && chord.family.is_none();
    match (chord.quality, chord.family) {
        (Q::Suspended(kind), family) => Kind {
            seventh: family.map(|family| if matches!(family, F::Major7 | F::MinorMajor7) { 1 } else { 0 }),
            ..triad(
                if matches!(kind, SuspendedType::Second) {
                    "suspended-second"
                } else {
                    "suspended-fourth"
                },
                0,
            )
        },
        (Q::Augmented, Some(F::Dominant7)) => Kind {
            name: "augmented-seventh",
            top: 7,
            sixth: false,
            seventh: None,
            fifth: 1,
        },
        (Q::Diminished, Some(F::Major7)) => Kind {
            name: "major-minor",
            top: 7,
            sixth: false,
            seventh: None,
            fifth: 0,
        },
        (_, Some(F::Major7)) => pick(["major-seventh", "major-ninth", "major-11th", "major-13th"]),
        (_, Some(F::Dominant7)) => pick(["dominant", "dominant-ninth", "dominant-11th", "dominant-13th"]),
        (_, Some(F::Minor7)) if top == 7 && flat_five => Kind {
            name: "half-diminished",
            top: 7,
            sixth: false,
            seventh: None,
            fifth: -1,
        },
        (_, Some(F::Minor7)) => pick(["minor-seventh", "minor-ninth", "minor-11th", "minor-13th"]),
        (_, Some(F::MinorMajor7)) => Kind {
            name: "major-minor",
            top: 7,
            sixth: false,
            seventh: None,
            fifth: 0,
        },
        (_, Some(F::HalfDiminished)) => Kind {
            name: "half-diminished",
            top: 7,
            sixth: false,
            seventh: None,
            fifth: -1,
        },
        (_, Some(F::FullyDiminished)) => Kind {
            name: "diminished-seventh",
            top: 7,
            sixth: false,
            seventh: None,
            fifth: -1,
        },
        (Q::Major, None) if sixth => Kind {
            sixth: true,
            ..triad("major-sixth", 0)
        },
        (Q::Minor, None) if sixth => Kind {
            sixth: true,
            ..triad("minor-sixth", 0)
        },
        (Q::Major, None) => triad("major", 0),
        (Q::Minor, None) => triad("minor", 0),
        (Q::Diminished, None) => triad("diminished", -1),
        (Q::Augmented, None) => triad("augmented", 1),
        (Q::Power, None) => triad("power", 0),
    }
}

/// The chord without what [`degrees_of`] says, as Keyflow writes it after
/// its root.
fn text_of(chord: &Chord) -> String {
    let mut plain = chord.clone();
    plain.alterations.clear();
    plain.omissions.clear();
    plain.bass = None;
    plain
        .additions
        .retain(|degree| *degree == ChordDegree::Sixth && chord.family.is_none());
    for extension in [
        &mut plain.extensions.ninth,
        &mut plain.extensions.eleventh,
        &mut plain.extensions.thirteenth,
    ] {
        if !matches!(extension, Some(ExtensionQuality::Natural)) {
            *extension = None;
        }
    }
    let whole = plain.to_string();
    whole.strip_prefix(&plain.root.to_string()).unwrap_or(&whole).to_owned()
}

/// How far a degree of `semitones` above the root is from the major scale's.
fn alter(degree: u8, semitones: u8) -> i8 {
    const SCALE: [i8; 7] = [0, 2, 4, 5, 7, 9, 11];
    let natural = SCALE[usize::from(degree.max(1) - 1) % 7];
    (semitones as i8 - natural)
        .rem_euclid(12)
        .wrapping_sub(if (semitones as i8 - natural).rem_euclid(12) > 6 { 12 } else { 0 })
}

fn degrees_of(chord: &Chord, kind: &Kind) -> Vec<Degree> {
    let mut out: Vec<Degree> = Vec::new();
    // What the kind has already is changed; the rest is added to it.
    let mut put = |value: u8, alter: i8| {
        let has = match value {
            1 | 3 | 5 => true,
            2 | 4 => false,
            6 => kind.sixth,
            7 => kind.top >= 7,
            _ => value <= kind.top,
        };
        let there = has && alter == if value == 5 { kind.fifth } else { 0 };
        if !there && !out.iter().any(|degree| degree.value == value && degree.alter == alter) {
            // Two of one degree (`7b9#9`): the second is one more.
            let changes = has && !out.iter().any(|degree| degree.value == value);
            out.push(Degree {
                value,
                alter,
                change: if changes { Change::Alter } else { Change::Add },
            });
        }
    };
    if let Some(seventh) = kind.seventh {
        put(7, seventh);
    }
    // The triad's own fifth, under a seventh whose kind has a perfect one.
    match chord.quality {
        ChordQuality::Augmented => put(5, 1),
        ChordQuality::Diminished => put(5, -1),
        _ => {}
    }
    let suspended = matches!(chord.quality, ChordQuality::Suspended(_));
    for (value, extension) in [
        (9, &chord.extensions.ninth),
        (11, &chord.extensions.eleventh),
        (13, &chord.extensions.thirteenth),
    ] {
        match extension {
            Some(ExtensionQuality::Flat) => put(value, -1),
            Some(ExtensionQuality::Sharp) => put(value, 1),
            // Above the kind's own top only where it has none.
            Some(ExtensionQuality::Natural) if suspended || value > kind.top => put(value, 0),
            Some(ExtensionQuality::Natural) | None => {}
        }
    }
    for degree in &chord.additions {
        let value = *degree as u8;
        if !(value == 6 && kind.sixth) {
            put(value, 0);
        }
    }
    for alteration in &chord.alterations {
        let value = alteration.degree as u8;
        put(value, alter(value, alteration.interval.semitones()));
    }
    for omitted in &chord.omissions {
        out.push(Degree {
            value: *omitted as u8,
            alter: 0,
            change: Change::Subtract,
        });
    }
    out
}
