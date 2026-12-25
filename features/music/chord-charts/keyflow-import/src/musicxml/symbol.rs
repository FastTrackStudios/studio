//! A score's chord symbol as Keyflow spells it.

use chord_chart::{Chord, Lexer};
use roxmltree::Node;
use spelling::{Interval, Letter, Spelling};

use super::read::{child, number_in, text_in};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Symbol {
    /// As it's written in a chart; `None` for "no chord".
    pub text: Option<String>,
    /// All of the score's symbol is in it.
    pub whole: bool,
    /// Whether the score prints it.
    pub shown: bool,
}

/// One `<degree>`: which, how altered, and what is done with it.
struct Degree {
    value: u8,
    alter: i8,
    subtract: bool,
}

impl Symbol {
    /// The symbol of a `<harmony>`, moved by `sounds`; none when it has no
    /// root Keyflow reads.
    pub(super) fn read(node: Node, sounds: Interval) -> Option<Symbol> {
        let kind = child(node, "kind");
        let name = kind.and_then(|kind| kind.text()).map_or("major", str::trim);
        if name == "none" {
            return Some(Symbol {
                text: None,
                whole: true,
                shown: node.attribute("print-object") != Some("no"),
            });
        }
        let root = spelt(child(node, "root")?, "root-step", "root-alter", sounds)?;
        let bass = child(node, "bass")
            .and_then(|bass| spelt(bass, "bass-step", "bass-alter", sounds))
            .map(|bass| format!("/{bass}"))
            .unwrap_or_default();
        let degrees: Vec<Degree> = node
            .children()
            .filter(|node| node.has_tag_name("degree"))
            .filter_map(|node| {
                Some(Degree {
                    value: number_in(node, "degree-value")?,
                    alter: number_in::<f64>(node, "degree-alter").unwrap_or(0.0).round().clamp(-2.0, 2.0) as i8,
                    subtract: text_in(node, "degree-type") == Some("subtract"),
                })
            })
            .collect();
        // A kind with no name of its own is known by the text it's shown with.
        let shown = kind.and_then(|kind| kind.attribute("text")).unwrap_or_default();
        let (suffix, known) = match suffix_of(name) {
            Some(suffix) => (suffix, true),
            None if reads(&format!("{root}{shown}"), &[]) => (shown, true),
            None => ("", false),
        };
        // `C7(b9,#9)` reads where `C7b9#9` loses its first alteration.
        for listed in [false, true] {
            let full = format!("{root}{}{bass}", with_degrees(suffix, &degrees, listed));
            if reads(&full, &degrees) {
                return Some(Symbol {
                    text: Some(full),
                    whole: known,
                    shown: true,
                });
            }
        }
        let plain = format!("{root}{suffix}{bass}");
        Some(Symbol {
            text: Some(if reads(&plain, &[]) { plain } else { format!("{root}{bass}") }),
            whole: false,
            shown: true,
        })
    }
}

fn spelt(node: Node, step: &str, alter: &str, sounds: Interval) -> Option<Spelling> {
    let letter = Letter::from_char(text_in(node, step)?.chars().next()?)?;
    let alter = number_in::<f64>(node, alter).unwrap_or(0.0).round() as i8;
    Some(Spelling::new(letter, alter.clamp(-2, 2)).transposed(sounds).simplified_past_one())
}

/// A name with two sharps or flats is one Keyflow's symbols don't write.
trait PastOne {
    fn simplified_past_one(self) -> Self;
}

impl PastOne for Spelling {
    fn simplified_past_one(self) -> Self {
        if self.accidental.abs() > 1 { self.simplified() } else { self }
    }
}

fn suffix_of(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "major" | "pedal" => "",
        "minor" => "m",
        "augmented" => "aug",
        "diminished" => "dim",
        "dominant" => "7",
        "major-seventh" => "maj7",
        "minor-seventh" => "m7",
        "diminished-seventh" => "dim7",
        "augmented-seventh" => "aug7",
        "half-diminished" => "m7b5",
        "major-minor" => "mMaj7",
        "major-sixth" => "6",
        "minor-sixth" => "m6",
        "dominant-ninth" => "9",
        "major-ninth" => "maj9",
        "minor-ninth" => "m9",
        "dominant-11th" => "11",
        "major-11th" => "maj11",
        "minor-11th" => "m11",
        "dominant-13th" => "13",
        "major-13th" => "maj13",
        "minor-13th" => "m13",
        "suspended-second" => "sus2",
        "suspended-fourth" => "sus4",
        "power" => "5",
        _ => return None,
    })
}

/// `suffix` with the score's degrees, in the order Keyflow reads them all:
/// a suspended chord's seventh before the `sus`, the changed extensions,
/// the changed fifth, what is added, what is left out. `listed`: what is
/// changed is a list in brackets.
fn with_degrees(suffix: &str, degrees: &[Degree], listed: bool) -> String {
    let kept = |value: u8, alter: i8| {
        degrees
            .iter()
            .any(|degree| !degree.subtract && (degree.value, degree.alter) == (value, alter))
    };
    let mut out = suffix.to_owned();
    let suspended = suffix.starts_with("sus");
    let seventh = suspended && (kept(7, 0) || kept(7, 1) || kept(7, -1));
    let mut inside: Vec<u8> = Vec::new();
    if seventh {
        let top = [13, 9].into_iter().find(|top| kept(*top, 0)).unwrap_or(7);
        inside = (7..=top).step_by(2).collect();
        out = format!("{}{top}{suffix}", if kept(7, 1) { "maj" } else { "" });
    }
    let mut changed: Vec<&Degree> = degrees
        .iter()
        .filter(|degree| !degree.subtract && degree.alter != 0 && degree.value != 7)
        .collect();
    changed.sort_by_key(|degree| (degree.value == 5, degree.value, degree.alter));
    let changed: Vec<String> = changed
        .into_iter()
        .map(|degree| format!("{}{}", if degree.alter < 0 { "b" } else { "#" }, degree.value))
        .collect();
    if listed && !changed.is_empty() {
        out.push_str(&format!("({})", changed.join(",")));
    } else {
        out.push_str(&changed.concat());
    }
    for degree in degrees
        .iter()
        .filter(|degree| !degree.subtract && degree.alter == 0 && !(seventh && inside.contains(&degree.value)))
    {
        match degree.value {
            // What a triad has already.
            1 | 3 | 5 => {}
            7 => out.push('7'),
            value => out.push_str(&format!("add{value}")),
        }
    }
    for degree in degrees.iter().filter(|degree| degree.subtract) {
        out.push_str(&format!("no{}", degree.value));
    }
    out
}

/// Whether Keyflow reads `symbol` whole, with every one of `degrees` in it
/// (or left out of it).
fn reads(symbol: &str, degrees: &[Degree]) -> bool {
    let tokens = Lexer::new(symbol.to_owned()).tokenize();
    let Ok(chord) = Chord::parse(&tokens) else { return false };
    // Of two changes of one degree (`b9`, `#9`) only the list has both.
    let changes = chord.alterations.iter().map(|change| change.interval.semitones());
    let sounds: Vec<u8> = chord
        .semitone_sequence()
        .into_iter()
        .chain(changes)
        .map(|semitones| semitones % 12)
        .collect();
    let above = |degree: &Degree| {
        const SCALE: [i8; 7] = [0, 2, 4, 5, 7, 9, 11];
        let natural = SCALE[usize::from(degree.value.max(1) - 1) % 7];
        // An added seventh is counted from a dominant's.
        let from = if degree.value == 7 { natural - 1 } else { natural };
        (from + degree.alter).rem_euclid(12) as u8
    };
    degrees.iter().all(|degree| sounds.contains(&above(degree)) != degree.subtract)
}
