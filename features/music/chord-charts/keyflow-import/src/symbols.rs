//! Chord symbols as other programs and chord sites write them, spelled the way
//! Keyflow reads them: `C-7`, `Cmin7`, `CΔ`, `Cø`, `C7+9` and iReal Pro's own
//! (`C^7`, `Ch7`, `C7sus`).
//!
//! A symbol is read into what it asks for ([`Quality`]), written in the few ways
//! Keyflow might take it, and the first the chart's own reader takes whole (every
//! note asked for is in the chord) is kept. One that reads no way at all loses its
//! alterations, then all but its triad, and that is said.

use std::collections::HashMap;

use chord_chart::{Chord, Lexer};

use crate::chordpro::is_one_chord;

/// What a chord's third and fifth are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Triad {
    #[default]
    Major,
    Minor,
    Diminished,
    HalfDiminished,
    Augmented,
    Power,
}

/// What a symbol asks for after its root.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Quality {
    triad: Triad,
    /// The seventh is a major one.
    major_seventh: bool,
    /// 6, 7, 9, 11, 13; 69 is a sixth and a ninth.
    top: Option<u8>,
    /// `sus2` or `sus4`.
    suspended: Option<u8>,
    /// Altered degrees: how many semitones, and which.
    changed: Vec<(i8, u8)>,
    added: Vec<u8>,
    left_out: Vec<u8>,
    /// `7alt`.
    altered: bool,
}

/// A chord symbol in its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Symbol {
    root: String,
    quality: Quality,
    bass: Option<String>,
}

/// Whether `text`, in a line of words, is a chord symbol: every character of it
/// accounted for, and not a word that happens to be one (`Go`, `Do`, `Ah`, `Emma`).
pub(crate) fn is_chord(text: &str) -> bool {
    let word = note(text).is_some_and(|(_, rest)| matches!(rest, "o" | "h" | "mma" | "oma"));
    !word && Symbol::read(text).is_some()
}

/// The chords of one file as Keyflow writes them, each worked out once.
#[derive(Default)]
pub(crate) struct Symbols {
    known: HashMap<String, Option<String>>,
    /// The symbols written with less than they asked for: as they were, and as they are.
    lessened: Vec<(String, String)>,
}

impl Symbols {
    /// `text` as Keyflow writes it; none when it isn't a chord.
    pub(crate) fn read(&mut self, text: &str) -> Option<String> {
        if let Some(known) = self.known.get(text) {
            return known.clone();
        }
        let written = Symbol::read(text).map(|symbol| {
            let (written, whole) = symbol.written();
            if !whole {
                self.lessened.push((text.to_owned(), written.clone()));
            }
            written
        });
        self.known.insert(text.to_owned(), written.clone());
        written
    }

    /// `was` is written `is`, whatever it asked for.
    pub(crate) fn lessen(&mut self, was: &str, is: &str) {
        self.known.insert(was.to_owned(), Some(is.to_owned()));
        self.lessened.push((was.to_owned(), is.to_owned()));
    }

    /// The symbols that lost something, in words.
    pub(crate) fn losses(&self) -> Vec<String> {
        self.lessened
            .iter()
            .map(|(was, is)| format!("The chord “{was}” is written “{is}”: Keyflow doesn't read the rest of it"))
            .collect()
    }
}

impl Symbol {
    fn read(text: &str) -> Option<Symbol> {
        if text.len() > 32 {
            return None;
        }
        let plain: String = text
            .chars()
            .map(|c| match c {
                '♯' => '#',
                '♭' => 'b',
                '–' | '−' => '-',
                '°' | 'º' => 'o',
                'ø' | 'Ø' => 'h',
                'Δ' | '△' => '^',
                c => c,
            })
            .collect();
        let (root, rest) = note(&plain)?;
        // `C6/9` isn't over a bass; `C6/9/G` is.
        let (quality, bass) = match rest.rsplit_once('/') {
            Some((quality, bass)) if !bass.starts_with(|c: char| c.is_ascii_digit()) => {
                let (bass, "") = note(bass)? else { return None };
                (quality, Some(bass))
            }
            _ => (rest, None),
        };
        Some(Symbol {
            root,
            quality: Quality::read(quality)?,
            bass,
        })
    }

    /// The symbol as Keyflow reads it, and whether all of it is there.
    fn written(&self) -> (String, bool) {
        let bass = self.bass.as_ref().map(|bass| format!("/{bass}")).unwrap_or_default();
        let less = [
            self.quality.clone(),
            // Its alterations and additions gone, then all but the triad.
            Quality {
                changed: Vec::new(),
                added: Vec::new(),
                left_out: Vec::new(),
                altered: false,
                ..self.quality.clone()
            },
            Quality {
                triad: self.quality.triad,
                ..Quality::default()
            },
        ];
        for (nth, quality) in less.iter().enumerate() {
            let asked = quality.sounds();
            // `C(b5)` without its brackets is C flat's.
            let natural = self.root.len() == 1;
            for way in quality.ways().into_iter().filter(|way| !(natural && way.starts_with(['b', '#']))) {
                let symbol = format!("{}{way}{bass}", self.root);
                if holds(&symbol, &asked) && is_one_chord(&symbol) {
                    return (symbol, nth == 0);
                }
            }
        }
        (self.root.clone(), false)
    }
}

/// A note's name at the start of `text`, and what follows it.
fn note(text: &str) -> Option<(String, &str)> {
    let mut chars = text.chars();
    let letter = chars.next().filter(|c| ('A'..='G').contains(c))?;
    let rest = chars.as_str();
    Some(match rest.chars().next() {
        Some(sign @ ('#' | 'b')) => (format!("{letter}{sign}"), &rest[1..]),
        _ => (letter.to_string(), rest),
    })
}

/// Whether Keyflow's reader finds all of `asked` (semitones over the root) in `symbol`.
fn holds(symbol: &str, asked: &[u8]) -> bool {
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
    asked.iter().all(|semitones| sounds.contains(semitones))
}

/// A degree's semitones over the root, in a major scale.
fn natural(degree: u8) -> i8 {
    const SCALE: [i8; 7] = [0, 2, 4, 5, 7, 9, 11];
    SCALE[usize::from(degree.max(1) - 1) % 7]
}

impl Quality {
    /// Read whole, or not at all.
    fn read(text: &str) -> Option<Quality> {
        let mut out = Quality::default();
        // Brackets and commas only group: `7(b9,#5)`, `m(maj7)`.
        let plain: String = text
            .chars()
            .filter(|c| !matches!(c, '(' | ')' | ',' | ' ' | '*' | '[' | ']'))
            .collect();
        let mut rest = plain.as_str();
        let mut first = true;
        while !rest.is_empty() {
            let word = |words: &[&str]| words.iter().find_map(|word| rest.strip_prefix(word));
            if first && rest.starts_with("madd") {
                out.triad = Triad::Minor;
                rest = &rest[1..];
            } else if let Some(after) = word(&["6/9", "69"]) {
                out.top = Some(69);
                rest = after;
            } else if let Some(after) = word(&["maj", "Maj", "MAJ", "ma", "Ma", "M", "^"]) {
                out.major_seventh = true;
                rest = after;
            } else if let Some(after) = word(&["dim", "Dim", "o"]).filter(|_| first) {
                out.triad = Triad::Diminished;
                rest = after;
            } else if let Some(after) = word(&["h"]).filter(|_| first) {
                out.triad = Triad::HalfDiminished;
                rest = after;
            } else if let Some(after) = word(&["min", "Min", "MIN", "mi", "m"]).filter(|_| first) {
                out.triad = Triad::Minor;
                rest = after;
            } else if let Some(after) = word(&["aug", "Aug"]).filter(|_| first) {
                out.triad = Triad::Augmented;
                rest = after;
            } else if let Some(after) = word(&["sus"]) {
                let (degree, after) = degree(after).filter(|(degree, _)| matches!(degree, 2 | 4)).unwrap_or((4, after));
                out.suspended = Some(degree);
                rest = after;
            } else if let Some(after) = word(&["alt"]) {
                out.altered = true;
                rest = after;
            } else if let Some(after) = word(&["add"]) {
                let (sign, after) = sign(after);
                let (degree, after) = degree(after)?;
                match sign {
                    0 => out.added.push(degree),
                    sign => out.changed.push((sign, degree)),
                }
                rest = after;
            } else if let Some(after) = word(&["omit", "no"]) {
                let (degree, after) = degree(after)?;
                out.left_out.push(degree);
                rest = after;
            } else if let (sign @ (-1 | 1), after) = sign(rest) {
                match degree(after) {
                    // `C-7` is a minor seventh, `C7-9` a flat ninth.
                    Some((_, _)) if first && matches!(rest.as_bytes()[0], b'-' | b'+') => {
                        out.triad = if sign < 0 { Triad::Minor } else { Triad::Augmented };
                        rest = after;
                    }
                    // `Cm-7`, `C#7`'s kin: a seventh is one or the other.
                    Some((7, after)) => {
                        out.top = Some(7);
                        out.major_seventh = sign > 0;
                        rest = after;
                    }
                    Some((degree, after)) => {
                        out.changed.push((sign, degree));
                        rest = after;
                    }
                    None if rest.starts_with('-') && first => {
                        out.triad = Triad::Minor;
                        rest = after;
                    }
                    None if rest.starts_with('+') => {
                        out.triad = Triad::Augmented;
                        rest = after;
                    }
                    None => return None,
                }
            } else {
                let (degree, after) = degree(rest)?;
                match degree {
                    2 => out.added.push(9),
                    3 => return None,
                    4 => out.added.push(4),
                    5 if out == Quality::default() => out.triad = Triad::Power,
                    5 => {}
                    top => out.top = Some(top),
                }
                rest = after;
            }
            first = false;
        }
        // `C^` and `Cmaj` with nothing after it: a triangle is a major seventh, a word is a plain major chord.
        if out.major_seventh && out.top.is_none() {
            if text.contains('^') || out.triad != Triad::Major {
                out.top = Some(7);
            } else {
                out.major_seventh = false;
            }
        }
        if out.altered && out.top.is_none() {
            out.top = Some(7);
        }
        Some(out)
    }

    /// The ways Keyflow might read it, the plainest first.
    fn ways(&self) -> Vec<String> {
        let top = match self.top {
            Some(69) => vec!["6/9".to_owned(), "69".to_owned(), "6add9".to_owned()],
            Some(top) => vec![top.to_string()],
            None => vec![String::new()],
        };
        let mut ways = Vec::new();
        for top in &top {
            let stems = match (self.triad, self.major_seventh) {
                (Triad::Power, _) => vec!["5".to_owned()],
                (Triad::HalfDiminished, _) => {
                    let top = if top.is_empty() { "7" } else { top };
                    vec![format!("m{top}b5")]
                }
                (Triad::Major, true) => vec![format!("maj{top}")],
                (Triad::Major, false) => vec![top.clone()],
                (Triad::Minor, true) => vec![format!("mMaj{top}"), format!("m(maj{top})")],
                (Triad::Minor, false) => vec![format!("m{top}")],
                (Triad::Diminished, true) => vec![format!("dimMaj{top}"), format!("dim(maj{top})")],
                (Triad::Diminished, false) => vec![format!("dim{top}")],
                (Triad::Augmented, true) => vec![format!("maj{top}#5"), format!("augMaj{top}")],
                (Triad::Augmented, false) => vec![format!("aug{top}"), format!("{top}#5")],
            };
            for stem in stems {
                let suspended = self.suspended.map(|degree| format!("sus{degree}")).unwrap_or_default();
                let altered = if self.altered { "alt" } else { "" };
                let changed: Vec<String> = self
                    .changed
                    .iter()
                    .map(|(sign, degree)| format!("{}{degree}", if *sign < 0 { "b" } else { "#" }))
                    .collect();
                let mut after = String::new();
                for degree in &self.added {
                    after.push_str(&format!("add{degree}"));
                }
                for degree in &self.left_out {
                    after.push_str(&format!("no{degree}"));
                }
                let (run, list) = (changed.concat(), format!("({})", changed.join(",")));
                match changed.len() {
                    0 => ways.push(format!("{stem}{altered}{suspended}{after}")),
                    // `C7(b9,#9)` reads where `C7b9#9` loses its first alteration.
                    _ => {
                        ways.push(format!("{stem}{altered}{run}{suspended}{after}"));
                        ways.push(format!("{stem}{altered}{suspended}{run}{after}"));
                        ways.push(format!("{stem}{altered}{suspended}{list}{after}"));
                    }
                }
            }
        }
        ways
    }

    /// The semitones over the root that make it this chord.
    fn sounds(&self) -> Vec<u8> {
        let mut out: Vec<i8> = Vec::new();
        match self.triad {
            _ if self.suspended.is_some() => {}
            Triad::Major => out.push(4),
            Triad::Minor => out.push(3),
            Triad::Diminished | Triad::HalfDiminished => out.extend([3, 6]),
            Triad::Augmented => out.extend([4, 8]),
            Triad::Power => out.push(7),
        }
        out.extend(self.suspended.map(natural));
        let seventh = match (self.major_seventh, self.triad) {
            (true, _) => 11,
            (false, Triad::Diminished) => 9,
            (false, _) => 10,
        };
        match self.top {
            Some(69) => out.extend([9, 2]),
            Some(6) => out.push(9),
            Some(7) => out.push(seventh),
            // What stands between the seventh and the top may be left to the player.
            Some(top) => out.extend([seventh, natural(top)]),
            None if self.triad == Triad::HalfDiminished => out.push(10),
            None => {}
        }
        // A changed degree isn't the plain one: `9b5`, `7sus`.
        for (sign, degree) in &self.changed {
            out.push(natural(*degree) + sign);
        }
        out.extend(self.added.iter().map(|degree| natural(*degree)));
        // What is left out isn't asked for.
        let without: Vec<i8> = match self.left_out.contains(&3) {
            true => vec![3, 4],
            false => Vec::new(),
        };
        out.into_iter()
            .filter(|semitones| !without.contains(semitones))
            .map(|semitones| semitones.rem_euclid(12) as u8)
            .collect()
    }
}

/// A sharp or a flat (`#`, `+`, `b`, `-`) at the start of `text`, and the rest; 0 for none.
fn sign(text: &str) -> (i8, &str) {
    match text.chars().next() {
        Some('#' | '+') => (1, &text[1..]),
        Some('b' | '-') => (-1, &text[1..]),
        _ => (0, text),
    }
}

/// A degree at the start of `text`, and the rest: a chord's are 2 to 7, 9, 11 and 13.
fn degree(text: &str) -> Option<(u8, &str)> {
    if let Some(after) = text.strip_prefix("11") {
        return Some((11, after));
    }
    if let Some(after) = text.strip_prefix("13") {
        return Some((13, after));
    }
    let first = text.bytes().next()?;
    matches!(first, b'2'..=b'7' | b'9').then(|| (first - b'0', &text[1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_programs_symbols_are_written_as_keyflow_reads_them() {
        let mut symbols = Symbols::default();
        for (was, is) in [
            ("C", "C"),
            ("Bb^7", "Bbmaj7"),
            ("C^", "Cmaj7"),
            ("Cmaj", "C"),
            ("F#-7", "F#m7"),
            ("F#min7", "F#m7"),
            ("Eh7", "Em7b5"),
            ("Eh", "Em7b5"),
            ("Eø7", "Em7b5"),
            ("Bo7", "Bdim7"),
            ("B°", "Bdim"),
            ("C7sus", "C7sus4"),
            ("Dsus", "Dsus4"),
            ("Dsus2", "Dsus2"),
            ("G7b9", "G7b9"),
            ("G7-9", "G7b9"),
            ("C-^7", "CmMaj7"),
            ("Am7/G", "Am7/G"),
            ("A♭", "Ab"),
            ("E5", "E5"),
            ("C2", "Cadd9"),
            ("Cmadd9", "Cmadd9"),
        ] {
            assert_eq!(symbols.read(was).as_deref(), Some(is), "{was}");
        }
        assert!(symbols.losses().is_empty(), "{:?}", symbols.losses());
    }

    #[test]
    fn every_symbol_keeps_its_root_and_bass() {
        let mut symbols = Symbols::default();
        for symbol in [
            "C69",
            "C6/9",
            "C-69",
            "C7alt",
            "C7b9#9",
            "C7b9sus",
            "C9sus",
            "C13sus",
            "C7susadd3",
            "C^7#11",
            "C^9#11",
            "C^7#5",
            "C-b6",
            "Ch9",
            "C+7",
            "C7#9#5",
            "C13#11",
            "Cadd9",
            "Cm(maj7)",
            "C7(b9,#5)",
            "C7(add13)",
            "C7no3",
            "Cmaj13#11",
        ] {
            for bass in ["", "/G", "/Bb"] {
                let written = symbols.read(&format!("{symbol}{bass}")).expect(symbol);
                assert!(written.starts_with('C') && written.ends_with(bass), "{symbol}{bass}: {written}");
                assert!(is_one_chord(&written), "{written} reads");
            }
        }
    }

    #[test]
    fn words_are_not_chords() {
        for word in [
            "", "Dad", "Go", "Do", "Ah", "Be", "Add", "Face", "Am I", "a", "H", "Gone", "C/", "Bridge", "Ebb", "C/G/E",
        ] {
            assert!(!is_chord(word), "{word}");
        }
        for chord in ["A", "Am", "E", "Edim", "Bb/D", "F#m7b5"] {
            assert!(is_chord(chord), "{chord}");
        }
    }
}
