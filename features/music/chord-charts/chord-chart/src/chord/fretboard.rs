//! Where a chord is held on a guitar's or a ukulele's neck: the shape for its
//! diagram, found from its notes, or written (`x32010`).

use std::fmt;

use super::Chord;
use crate::key::Key;
use crate::primitives::Note;

/// An instrument whose neck a chart can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fretted {
    Guitar,
    Ukulele,
}

/// The names of [`Fretted`]'s instruments, as a chart writes them.
pub const FRETTED: [&str; 2] = ["guitar", "ukulele"];

/// The frets a hand reaches from its first finger, that one included.
const REACH: u8 = 4;

/// The highest fret a hand starts at.
const HIGHEST: u8 = 10;

/// The highest fret a written shape can have.
const LAST_FRET: u8 = 24;

impl Fretted {
    /// The instrument written `name`.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_lowercase().as_str() {
            "guitar" => Some(Self::Guitar),
            "ukulele" => Some(Self::Ukulele),
            _ => None,
        }
    }

    /// Its open strings' pitches, as a diagram draws them from the left.
    #[must_use]
    pub const fn strings(self) -> &'static [u8] {
        match self {
            Self::Guitar => &[40, 45, 50, 55, 59, 64],
            Self::Ukulele => &[67, 60, 64, 69],
        }
    }

    /// Whether the string drawn first is the lowest, and so the bass.
    const fn has_bass(self) -> bool {
        matches!(self, Self::Guitar)
    }
}

/// A chord's shape: each string's fret, 0 open, None silent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape {
    pub frets: Vec<Option<u8>>,
}

impl Shape {
    /// A shape as players write it: `x32010`, or with dashes for frets past
    /// 9: `x-10-12-12-11-10`.
    #[must_use]
    pub fn parse(written: &str) -> Option<Self> {
        let written = written.trim();
        let fret = |one: &str| match one {
            "x" | "X" => Some(None),
            one => one.parse().ok().filter(|fret| *fret <= LAST_FRET).map(Some),
        };
        let frets: Option<Vec<Option<u8>>> = if written.contains('-') {
            written.split('-').map(fret).collect()
        } else {
            written.chars().map(|c| fret(c.encode_utf8(&mut [0; 4]))).collect()
        };
        let frets = frets?;
        ([4, 6].contains(&frets.len()) && frets.iter().any(Option::is_some)).then_some(Self { frets })
    }

    /// Whether it is `chord` in `key`, which a shape written for a number
    /// isn't in every key. A player's own may leave notes out, or add one
    /// over the chord's bass.
    #[must_use]
    pub fn sounds(&self, chord: &Chord, key: Option<&Key>, on: Fretted) -> bool {
        let Some(root) = chord.root.resolve(key) else { return true };
        let bass = chord
            .bass
            .as_ref()
            .and_then(|bass| bass.resolve(key))
            .map(|bass| bass.semitone % 12);
        let mut tones: Vec<u8> = chord.pitch_classes().iter().map(|from| (root.semitone + from) % 12).collect();
        tones.extend(bass);
        let strings = on.strings().iter().zip(&self.frets);
        let mut heard: Vec<u8> = strings.filter_map(|(open, fret)| Some((open + (*fret)?) % 12)).collect();
        let lowest = heard.first().copied();
        heard.sort_unstable();
        heard.dedup();
        let added = heard.iter().filter(|note| !tones.contains(note)).count();
        let on_its_bass = !on.has_bass() || lowest == Some(root.semitone % 12) || lowest == bass;
        added == 0 || (added * 2 < heard.len() && on_its_bass)
    }

    /// The fret its diagram starts at: 1, unless it doesn't fit from there.
    #[must_use]
    pub fn first_fret(&self) -> u8 {
        if self.highest() <= REACH { 1 } else { self.lowest() }
    }

    /// The frets its diagram shows: at least a hand's reach.
    #[must_use]
    pub fn shown(&self) -> u8 {
        (self.highest() + 1).saturating_sub(self.first_fret()).max(REACH)
    }

    /// The fret one finger lies across, and the strings (the first and the
    /// last, from 0) it holds.
    #[must_use]
    pub fn barre(&self) -> Option<(u8, usize, usize)> {
        barre(&self.frets)
    }

    fn pressed(&self) -> impl Iterator<Item = u8> + '_ {
        self.frets.iter().flatten().copied().filter(|fret| *fret > 0)
    }

    fn highest(&self) -> u8 {
        self.pressed().max().unwrap_or(0)
    }

    fn lowest(&self) -> u8 {
        self.pressed().min().unwrap_or(1)
    }
}

/// As players write it, [`Shape::parse`]d back.
impl fmt::Display for Shape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let between = if self.highest() > 9 { "-" } else { "" };
        for (n, fret) in self.frets.iter().enumerate() {
            let before = if n > 0 { between } else { "" };
            match fret {
                Some(fret) => write!(f, "{before}{fret}")?,
                None => write!(f, "{before}x")?,
            }
        }
        Ok(())
    }
}

/// The lowest fret held on several strings with nothing open or silent from
/// the first of them on: one finger holds it.
fn barre(frets: &[Option<u8>]) -> Option<(u8, usize, usize)> {
    let low = frets.iter().flatten().copied().filter(|fret| *fret > 0).min()?;
    let first = frets.iter().position(|fret| *fret == Some(low))?;
    let last = frets.iter().rposition(|fret| *fret == Some(low))?;
    (last > first && frets[first..].iter().all(|fret| fret.is_some_and(|fret| fret >= low))).then_some((low, first, last))
}

/// The notes a shape is looked for with, as pitch classes.
struct Wanted {
    /// The chord's notes from its root, 0 to 11.
    from_root: Vec<u8>,
    /// Those it can sound.
    any: Vec<u8>,
    /// Those it must: a chord of four notes or more can go without its fifth.
    all: Vec<u8>,
    bass: u8,
    fifth: Option<u8>,
    /// Open strings suit it: a chord players know in the open position.
    open: bool,
}

impl Wanted {
    fn new(chord: &Chord, key: Option<&Key>) -> Option<Self> {
        let pitch = |root: &crate::primitives::RootNotation| root.resolve(key).map(|note| note.semitone() % 12);
        let root = pitch(&chord.root)?;
        let bass = chord.bass.as_ref().and_then(pitch).unwrap_or(root);
        let from_root = chord.pitch_classes();
        let notes: Vec<u8> = from_root.iter().map(|from| (root + from) % 12).collect();
        let fifth = from_root.contains(&7).then_some((root + 7) % 12);
        let all = notes
            .iter()
            .copied()
            .filter(|note| notes.len() < 4 || Some(*note) != fifth)
            .collect();
        let mut any = notes;
        any.push(bass);
        let open = match root {
            2 | 4 | 9 => true,
            0 | 7 => !from_root.contains(&3),
            11 => from_root.contains(&4) && from_root.contains(&10),
            _ => false,
        };
        Some(Self {
            from_root,
            any,
            all,
            bass,
            fifth,
            open,
        })
    }

    /// How hard `frets` is to hold and how thin it sounds, the least the
    /// best; None when it can't be held, or isn't the chord.
    fn cost(&self, on: Fretted, frets: &[Option<u8>]) -> Option<u32> {
        let strings = on.strings();
        let sounding: Vec<u8> = strings
            .iter()
            .zip(frets)
            .filter_map(|(open, fret)| fret.map(|fret| (open + fret) % 12))
            .collect();
        let right_bass = !on.has_bass() || sounding.first() == Some(&self.bass);
        if !right_bass || !self.all.iter().all(|note| sounding.contains(note)) {
            return None;
        }
        let pressed: Vec<u32> = frets
            .iter()
            .flatten()
            .filter(|fret| **fret > 0)
            .map(|fret| u32::from(*fret))
            .collect();
        let (low, high) = (pressed.iter().min().map_or(0, |n| *n), pressed.iter().max().map_or(0, |n| *n));
        let opens = (sounding.len() - pressed.len()) as u32;
        let near = high <= u32::from(REACH);
        let held = barre(frets);
        let saved = held.map_or(0, |(fret, ..)| pressed.iter().filter(|n| **n == u32::from(fret)).count() as u32 - 1);
        let fingers = pressed.len() as u32 - saved;
        if fingers > 4 || (opens > 0 && !near) {
            return None;
        }
        // In hundredths of a finger.
        let mut cost = fingers * 100 + (high - low) * 60 + (strings.len() - sounding.len()) as u32 * 110;
        cost += if near { 0 } else { low * 45 };
        cost += if held.is_some() { 60 } else { 0 };
        cost += if self.fifth.is_some_and(|fifth| !sounding.contains(&fifth)) {
            50
        } else {
            0
        };
        cost += if on.has_bass() && !self.open { opens * 200 } else { 0 };
        Some(cost)
    }
}

/// The shape `chord` is held in: its bass lowest, every note of it there, the
/// easiest for a hand. None when no hand holds it, or its root has no note
/// (a degree with no `key`).
#[must_use]
pub fn shape_of(chord: &Chord, key: Option<&Key>, on: Fretted) -> Option<Shape> {
    let wanted = Wanted::new(chord, key)?;
    let strings = on.strings();
    let most_silent = strings.len() - 4;
    let mut best: Option<(u32, Vec<Option<u8>>)> = None;
    for first in 1..=HIGHEST {
        let choices: Vec<Vec<u8>> = strings
            .iter()
            .map(|open| {
                std::iter::once(0)
                    .chain(first..first + REACH)
                    .filter(|fret| wanted.any.contains(&((open + fret) % 12)))
                    .collect()
            })
            .collect();
        // Only the low strings are left out.
        for silent in 0..=most_silent {
            each(&choices[silent..], &mut Vec::new(), &mut |held| {
                let frets: Vec<Option<u8>> = std::iter::repeat_n(None, silent)
                    .chain(held.iter().map(|fret| Some(*fret)))
                    .collect();
                if let Some(cost) = wanted.cost(on, &frets)
                    && best.as_ref().is_none_or(|(least, _)| cost < *least)
                {
                    best = Some((cost, frets));
                }
            });
        }
    }
    best.map(|(_, frets)| Shape { frets })
}

/// Every way to take one of each of `choices`, given to `found`.
fn each(choices: &[Vec<u8>], held: &mut Vec<u8>, found: &mut impl FnMut(&[u8])) {
    let Some((first, rest)) = choices.split_first() else {
        found(held);
        return;
    };
    for fret in first {
        held.push(*fret);
        each(rest, held, found);
        held.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(symbol: &str, on: Fretted) -> String {
        let tokens = crate::parsing::Lexer::new(symbol.to_owned()).tokenize();
        let chord = Chord::parse(&tokens).expect(symbol);
        let shape = shape_of(&chord, None, on).expect(symbol);
        shape
            .frets
            .iter()
            .map(|fret| fret.map_or("x".to_owned(), |n| n.to_string()))
            .collect()
    }

    /// The shapes a guitarist knows, found from the notes.
    #[test]
    fn a_guitar_s_chords_are_held_as_players_hold_them() {
        for (symbol, shape) in [
            ("C", "x32010"),
            ("D", "xx0232"),
            ("E", "022100"),
            ("F", "133211"),
            ("G", "320003"),
            ("A", "x02220"),
            ("Am", "x02210"),
            ("Bm", "x24432"),
            ("Cm", "x35543"),
            ("Dm", "xx0231"),
            ("Em", "022000"),
            ("F#m", "244222"),
            ("Bb", "x13331"),
            ("Am7", "x02010"),
            ("Bm7", "x24232"),
            ("D7", "xx0212"),
            ("B7", "x21202"),
            ("Cmaj7", "x32000"),
            ("Dsus4", "xx0233"),
            ("D/F#", "200232"),
            ("C/G", "332010"),
        ] {
            assert_eq!(held(symbol, Fretted::Guitar), shape, "{symbol}");
        }
    }

    #[test]
    fn a_ukulele_s_chords_are_held_as_players_hold_them() {
        for (symbol, shape) in [("C", "0003"), ("F", "2010"), ("G", "0232"), ("Am", "2000"), ("G7", "0212")] {
            assert_eq!(held(symbol, Fretted::Ukulele), shape, "{symbol}");
        }
    }

    #[test]
    fn a_written_shape_is_read_and_a_wrong_one_is_not() {
        let high = Shape::parse("x-10-12-12-11-10").expect("read");
        assert_eq!((high.first_fret(), high.shown(), high.barre()), (10, 4, Some((10, 1, 5))));
        let open = Shape::parse("x32010").expect("read");
        assert_eq!((open.first_fret(), open.shown(), open.barre()), (1, 4, None));
        for wrong in ["", "xxxxxx", "x3201", "x32o10", "x-99-1-1-1-1"] {
            assert_eq!(Shape::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_players_own_shape_is_its_chord_in_one_key() {
        let is = |shape: &str, chord: &str, key: &str| {
            let chord = Chord::parse(&crate::parsing::Lexer::new(chord.to_owned()).tokenize()).expect(chord);
            let key = Key::parse(key).expect("a key");
            Shape::parse(shape).expect("a shape").sounds(&chord, Some(&key), Fretted::Guitar)
        };
        for (shape, chord, key) in [
            ("x33211", "4", "C"),
            ("x24400", "5", "E"),
            ("x3x003", "5/1", "C"),
            ("x32033", "1", "C"),
        ] {
            assert!(is(shape, chord, key), "{shape} is {chord} in {key}");
        }
        for (shape, chord, key) in [
            ("x33211", "4", "G"),
            ("x32010", "1", "F"),
            ("x355xx", "1", "G"),
            ("133211", "4", "D"),
        ] {
            assert!(!is(shape, chord, key), "{shape} isn't {chord} in {key}");
        }
    }
}
