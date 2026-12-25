//! Chords recognised from notes, simply: each felt beat's notes are held against a
//! list of chords.
//!
//! 1. A beat with three or more different notes is the chord that fits them best:
//!    none missing but a seventh chord's fifth, at most one foreign, the root in the
//!    bass if it can be.
//! 2. A beat with fewer is part of the chord before it when its notes are in that
//!    chord; else the notes of its half of the bar, then of the whole bar, are taken
//!    together (an arpeggio).
//! 3. A bass that walks inside a bar changes no chord.
//!
//! What fits nothing holds the chord before it, and the bar is counted as unclear.

use spelling::Spelling;

use super::{Grid, Note, Span, struck};
use crate::bars::{Bar, Sound, Struck};
use crate::symbols::Symbols;

/// The chords known, the plainest first: how they're written, and the semitones over the root.
const CHORDS: [(&str, &[u8]); 24] = [
    ("", &[0, 4, 7]),
    ("m", &[0, 3, 7]),
    ("7", &[0, 4, 7, 10]),
    ("maj7", &[0, 4, 7, 11]),
    ("m7", &[0, 3, 7, 10]),
    ("sus4", &[0, 5, 7]),
    ("sus2", &[0, 2, 7]),
    ("dim", &[0, 3, 6]),
    ("aug", &[0, 4, 8]),
    ("6", &[0, 4, 7, 9]),
    ("m6", &[0, 3, 7, 9]),
    ("m7b5", &[0, 3, 6, 10]),
    ("dim7", &[0, 3, 6, 9]),
    ("7sus4", &[0, 5, 7, 10]),
    ("mMaj7", &[0, 3, 7, 11]),
    ("add9", &[0, 2, 4, 7]),
    ("madd9", &[0, 2, 3, 7]),
    ("9", &[0, 2, 4, 7, 10]),
    ("maj9", &[0, 2, 4, 7, 11]),
    ("m9", &[0, 2, 3, 7, 10]),
    ("7b9", &[0, 1, 4, 7, 10]),
    ("7#9", &[0, 3, 4, 7, 10]),
    ("13", &[0, 2, 4, 7, 9, 10]),
    ("5", &[0, 7]),
];

/// The most a chord may be off the notes and still be them.
const FAR: u32 = 5;

/// The pitch classes sounding, a bit each, and the lowest note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Heard {
    classes: u16,
    lowest: Option<u8>,
}

impl Heard {
    fn count(self) -> u32 {
        self.classes.count_ones()
    }

    fn with(self, other: Heard) -> Heard {
        Heard {
            classes: self.classes | other.classes,
            lowest: [self.lowest, other.lowest].into_iter().flatten().min(),
        }
    }

    fn is_in(self, chord: &Found) -> bool {
        self.classes & !chord.classes == 0
    }
}

/// A chord found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Found {
    root: u8,
    kind: usize,
    bass: u8,
    classes: u16,
}

impl Found {
    fn is_as(&self, other: &Found) -> bool {
        (self.root, self.kind) == (other.root, other.kind)
    }
}

/// The chord nearest `heard`, if one is near.
fn nearest(heard: Heard) -> Option<Found> {
    let lowest = heard.lowest? % 12;
    let mut best: Option<(u32, Found)> = None;
    for (kind, (_, sounds)) in CHORDS.iter().enumerate() {
        for root in 0..12u8 {
            let classes = sounds.iter().fold(0u16, |classes, sound| classes | 1 << ((root + sound) % 12));
            let missing = classes & !heard.classes;
            let foreign = heard.classes & !classes;
            // A seventh chord is one without its fifth.
            let fifth = 1u16 << ((root + 7) % 12);
            let shell = sounds.len() >= 4 && sounds.contains(&7) && missing == fifth && heard.count() >= 3;
            if (missing != 0 && !shell) || foreign.count_ones() > 1 {
                continue;
            }
            // Two notes are a chord only as a root and its fifth.
            if heard.count() < 3 && !(sounds.len() == 2 && lowest == root) {
                continue;
            }
            // A foreign bass is a bass under the chord; a foreign note above it, a passing one.
            let added = matches!(CHORDS[kind].0, "add9" | "madd9");
            let far = u32::from(shell) * 2
                + match (foreign.count_ones(), foreign == 1 << lowest) {
                    (0, _) => 0,
                    (_, true) => 4,
                    (_, false) => FAR,
                }
                // `F/G`, not `Fadd9/G`.
                + match lowest == root || foreign == 1 << lowest {
                    true => 0,
                    false if added => 5,
                    false => 2,
                };
            let found = Found {
                root,
                kind,
                bass: lowest,
                classes,
            };
            // A power chord with anything over it is another chord, or none.
            if far <= FAR && !(sounds.len() == 2 && foreign != 0) && best.is_none_or(|(least, _)| far < least) {
                best = Some((far, found));
            }
        }
    }
    best.map(|(_, found)| found)
}

/// The chords of `notes` put on `bars`; how many bars had notes that make none.
pub(super) fn chords(notes: &[Note], grid: &Grid, quarter: u64, bars: &mut [Bar]) -> usize {
    let mut notes = notes.to_vec();
    notes.sort_by_key(|note| note.from);
    let mut coming = notes.into_iter().peekable();
    let mut sounding: Vec<Note> = Vec::new();
    let mut symbols = Symbols::default();
    let mut held: Option<Found> = None;
    let mut unclear = 0;
    let mut key = first_key(bars, grid);
    for (bar, span) in bars.iter_mut().zip(&grid.bars) {
        if let Some(own) = bar.key.as_deref().and_then(fifths_of) {
            key = Some(own);
        }
        // The notes that can sound in this bar.
        sounding.retain(|note| note.to + quarter / 4 > span.from);
        while let Some(note) = coming.next_if(|note| note.from < span.to + quarter / 4) {
            sounding.push(note);
        }
        let beats = heard(&sounding, *span, quarter);
        if beats.iter().all(|beat| beat.count() == 0) {
            held = None;
            continue;
        }
        let (found, clear) = settled(&beats, held);
        unclear += usize::from(!clear);
        let felt = span.felt();
        let mut before: Option<Option<Found>> = None;
        for (nth, chord) in found.iter().enumerate() {
            if before == Some(*chord) {
                continue;
            }
            let at = nth as u32 * felt;
            before = Some(*chord);
            bar.struck.push(match chord {
                Some(chord) => {
                    let name = name(chord, key, &mut symbols);
                    struck(at, &name)
                }
                None => Struck::new(at, Sound::Silent),
            });
        }
        held = found.last().copied().flatten();
    }
    unclear
}

/// The key the song starts in, as fifths: its first bar's, already moved or not.
fn first_key(bars: &[Bar], grid: &Grid) -> Option<i32> {
    debug_assert_eq!(bars.len(), grid.bars.len());
    bars.first().and_then(|bar| bar.key.as_deref()).and_then(fifths_of)
}

/// How many sharps a key written `#Em` has.
pub(super) fn fifths_of(key: &str) -> Option<i32> {
    let key = key.strip_prefix('#')?;
    let (tonic, minor) = key.strip_suffix('m').map_or((key, false), |tonic| (tonic, true));
    Some(Spelling::parse(tonic)?.fifths() - if minor { 3 } else { 0 })
}

/// What sounds on each felt beat of a bar: a note is on a beat it fills a quarter
/// of, its ends taken to the nearest sixteenth.
fn heard(notes: &[Note], span: Span, quarter: u64) -> Vec<Heard> {
    let felt = u64::from(span.felt());
    let count = u64::from(span.meter.0) / felt;
    let length = (span.to - span.from) / count.max(1);
    let grid = (quarter / 4).max(1);
    let near = |at: u64| (at + grid / 2) / grid * grid;
    (0..count)
        .map(|nth| {
            let (from, to) = (span.from + nth * length, span.from + (nth + 1) * length);
            notes
                .iter()
                .filter(|note| {
                    let (start, end) = (near(note.from).max(from), near(note.to).max(near(note.from) + 1).min(to));
                    end > start && (end - start) * 4 >= length
                })
                .fold(Heard::default(), |heard, note| {
                    heard.with(Heard {
                        classes: 1 << (note.pitch % 12),
                        lowest: Some(note.pitch),
                    })
                })
        })
        .collect()
}

/// The chord of every beat of a bar, `held` the one before it; and whether all of
/// its notes were made something of. None: nothing has sounded yet.
fn settled(beats: &[Heard], held: Option<Found>) -> (Vec<Option<Found>>, bool) {
    let mut out: Vec<Option<Found>> = Vec::with_capacity(beats.len());
    let together = |range: &[Heard]| range.iter().fold(Heard::default(), |all, beat| all.with(*beat));
    let half = beats.len().div_ceil(2);
    let mut clear = true;
    for (nth, beat) in beats.iter().enumerate() {
        let before = out.last().copied().flatten().or(held);
        // The chord goes on through a rest, a note of its own, and a walking bass.
        let own = if beat.count() >= 3 { nearest(*beat) } else { None };
        let found = match (own, before) {
            (Some(own), Some(before)) if nth > 0 && own.is_as(&before) => Some(before),
            // Less of the same chord over the same bass, later in the bar, is still it.
            (Some(own), Some(before)) if nth > 0 && own.bass == before.bass && beat.is_in(&before) => Some(before),
            (Some(own), _) => Some(own),
            (None, Some(before)) if beat.count() == 0 || (beat.is_in(&before) && !(nth == 0 && struck_anew(beats, &before))) => {
                Some(before)
            }
            (None, before) if beat.count() == 0 => before,
            (None, before) => {
                let side = if nth < half { &beats[..half] } else { &beats[half..] };
                let pooled = nearest(together(side))
                    .or_else(|| nearest(together(beats)))
                    .or_else(|| nearest(*beat));
                clear &= pooled.is_some();
                pooled.or(before)
            }
        };
        out.push(found);
    }
    (out, clear)
}

/// Whether the bar's notes together, all of them, are another chord than `before`:
/// an arpeggio that starts on a note the last chord had too.
fn struck_anew(beats: &[Heard], before: &Found) -> bool {
    let together = |range: &[Heard]| range.iter().fold(Heard::default(), |all, beat| all.with(*beat));
    let another = |all: Heard| !all.is_in(before) && nearest(all).is_some();
    // The whole bar is one chord's only when no beat of it is a chord by itself.
    let broken = beats.iter().all(|beat| beat.count() < 3);
    another(together(&beats[..beats.len().div_ceil(2)])) || (broken && another(together(beats)))
}

/// The chord's symbol, spelled for a key of `fifths` sharps (none known: the usual names).
fn name(chord: &Found, fifths: Option<i32>, symbols: &mut Symbols) -> String {
    let root = spelt(chord.root, fifths);
    let bass = if chord.bass == chord.root {
        String::new()
    } else {
        format!("/{}", spelt(chord.bass, fifths))
    };
    let plain = format!("{root}{}{bass}", CHORDS[chord.kind].0);
    symbols.read(&plain).unwrap_or(plain)
}

/// A pitch class by name: the one nearest the key on the circle of fifths. With no
/// key, the names charts use most: `Bb`, `Eb`, `Ab`, `Db`, `F#`.
pub(super) fn spelt(class: u8, fifths: Option<i32>) -> Spelling {
    // The key's own seven notes stand from one before its tonic to five after it.
    let middle = fifths.map_or(0, |fifths| fifths + 1);
    let sharp = i32::from(class) * 7 % 12;
    let near = (sharp - middle + 5).rem_euclid(12) + middle - 5;
    // `Cb`, `Fb`, `E#` and `B#` are only for keys that have them.
    let own = fifths.map_or(-6..=6, |fifths| fifths - 1..=fifths + 5);
    Spelling::from_fifths(match near {
        ..=-7 if !own.contains(&near) => near + 12,
        11.. if !own.contains(&near) => near - 12,
        near => near,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(pitches: &[u8]) -> Option<String> {
        let heard = pitches.iter().fold(Heard::default(), |heard, pitch| {
            heard.with(Heard {
                classes: 1 << (pitch % 12),
                lowest: Some(*pitch),
            })
        });
        nearest(heard).map(|found| name(&found, None, &mut Symbols::default()))
    }

    #[test]
    fn notes_are_the_chord_they_make() {
        for (pitches, chord) in [
            (&[48, 52, 55][..], "C"),
            (&[52, 55, 60], "C/E"),
            (&[57, 60, 64], "Am"),
            (&[57, 60, 64, 67], "Am7"),
            (&[48, 57, 64, 67], "C6"),
            (&[43, 53, 59], "G7"),
            (&[43, 53, 59, 62], "G7"),
            (&[48, 53, 55], "Csus4"),
            (&[59, 62, 65], "Bdim"),
            (&[59, 62, 65, 69], "Bm7b5"),
            (&[59, 62, 65, 68], "Bdim7"),
            (&[48, 55], "C5"),
            (&[55, 57, 60, 65], "F/G"),
            (&[48, 52, 55, 58, 62], "C9"),
            (&[51, 55, 58], "Eb"),
            (&[54, 58, 61], "F#"),
        ] {
            assert_eq!(of(pitches).as_deref(), Some(chord), "{pitches:?}");
        }
        assert_eq!(of(&[48]), None);
        assert_eq!(of(&[48, 49, 50, 51]), None);
        assert_eq!(of(&[]), None);
    }

    #[test]
    fn a_note_is_named_by_its_key() {
        let names = |fifths: i32| {
            (0..12)
                .map(|class| spelt(class, Some(fifths)).to_string())
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(names(0), "C C# D Eb E F F# G Ab A Bb B");
        assert_eq!(names(4), "C C# D D# E F F# G G# A A# B");
        assert_eq!(names(-4), "C Db D Eb E F Gb G Ab A Bb B");
    }
}
