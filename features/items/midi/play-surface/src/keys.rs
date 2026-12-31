//! The piano's keys: where each is drawn, and which is under a finger. All
//! across is 0 to 1, whatever it's drawn at.

/// The highest C the keys may start from.
pub const HIGHEST_LOW: u8 = 108;
/// How far down the black keys reach.
pub const BLACK_HEIGHT: f64 = 0.6;
/// The keys of a piano: what the overview shows.
pub const PIANO: std::ops::RangeInclusive<u8> = 21..=108;

const WHITES: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];

/// One key as drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    pub note: u8,
    pub black: bool,
    pub left: f64,
    pub width: f64,
}

#[must_use]
pub fn is_black(note: u8) -> bool {
    !WHITES.contains(&(note % 12))
}

/// How many white keys fit `width` px, each wide enough for a finger.
#[must_use]
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a small count")]
pub fn whites_in(width: f64) -> u8 {
    // An octave and the C over it at the least; never more than a piano has.
    (width / 38.0).clamp(8.0, 36.0) as u8
}

/// The `whites` white keys from the C `low` up, and the black ones between
/// them, as drawn: the white first, the black over them.
#[must_use]
pub fn keys(low: u8, whites: u8) -> Vec<Key> {
    let one = 1.0 / f64::from(whites.max(1));
    let mut white = Vec::new();
    let mut black = Vec::new();
    for n in 0..whites {
        let left = f64::from(n) * one;
        let Some(note) = white_note(low, n) else { break };
        white.push(Key {
            note,
            black: false,
            left,
            width: one,
        });
        let width = one * 0.6;
        if note < 127 && is_black(note + 1) && n + 1 < whites {
            black.push(Key {
                note: note + 1,
                black: true,
                left: left + one - width / 2.0,
                width,
            });
        }
    }
    white.extend(black);
    white
}

/// The `n`th white key from the C `low`.
fn white_note(low: u8, n: u8) -> Option<u8> {
    let note = u16::from(low) + 12 * u16::from(n / 7) + u16::from(WHITES[usize::from(n % 7)]);
    u8::try_from(note).ok().filter(|note| *note < 128)
}

/// The key under a finger at `x`, `y` (0 to 1) of the keys drawn from
/// `low`; none off them.
#[must_use]
pub fn key_at(x: f64, y: f64, low: u8, whites: u8) -> Option<u8> {
    if !(0.0..1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
        return None;
    }
    let over = |key: &&Key| x >= key.left && x < key.left + key.width && (!key.black || y < BLACK_HEIGHT);
    // The black ones lie over the white.
    keys(low, whites).iter().rev().find(over).map(|key| key.note)
}

/// The note at `x` (0 to 1) of the whole piano, as its overview draws it.
#[must_use]
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "within a piano")]
pub fn overview_note(x: f64) -> u8 {
    let (first, last) = (f64::from(*PIANO.start()), f64::from(*PIANO.end()));
    (first + x.clamp(0.0, 1.0) * (last - first)).round() as u8
}

/// Where the `whites` keys drawn from `low` lie in the overview: left and
/// width, 0 to 1.
#[must_use]
pub fn overview(low: u8, whites: u8) -> (f64, f64) {
    let (first, last) = (f64::from(*PIANO.start()), f64::from(*PIANO.end()));
    let at = |note: f64| ((note - first) / (last - first)).clamp(0.0, 1.0);
    let high = white_note(low, whites.saturating_sub(1)).unwrap_or(127);
    let left = at(f64::from(low));
    (left, at(f64::from(high)) - left)
}

/// A C by its octave, middle C being C4; none for another note.
#[must_use]
pub fn c_name(note: u8) -> Option<String> {
    (note.is_multiple_of(12)).then(|| format!("C{}", i16::from(note / 12) - 1))
}
