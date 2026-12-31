//! What the computer's keys play: a row of letters as white keys with the
//! black ones over it, or four rows of four as pads.

use crate::{BEND, Shown, pads::BANK};

/// What a key does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typed {
    /// This many keys up from the lowest C drawn.
    Note(u8),
    /// This pad of the bank drawn.
    Pad(usize),
    Octave(i8),
    Velocity(i8),
    /// While it's down.
    Sustain,
    Modulation(u8),
    /// While it's down.
    Bend(i16),
}

/// The letters that are piano keys, from the lowest C up.
const LETTERS: [&str; 18] = [
    "a", "w", "s", "e", "d", "f", "t", "g", "y", "h", "u", "j", "k", "o", "l", "p", ";", "'",
];
/// The keys that are pads: the bank's first at the bottom left, as pads are laid out.
const PADS: [&str; BANK] = ["z", "x", "c", "v", "a", "s", "d", "f", "q", "w", "e", "r", "1", "2", "3", "4"];
const VELOCITY_STEP: i8 = 10;

/// What `key` does while `shown` is up, named as the keymap names keys;
/// none: it's not the surface's. A capital never is: it's typed with Shift.
#[must_use]
pub fn typed(key: &str, shown: Shown) -> Option<Typed> {
    if key == "tab" {
        return Some(Typed::Sustain);
    }
    if shown == Shown::Pads {
        return PADS.iter().position(|one| *one == key).map(Typed::Pad);
    }
    if let Some(up) = LETTERS.iter().position(|one| *one == key) {
        return u8::try_from(up).ok().map(Typed::Note);
    }
    Some(match key {
        "z" => Typed::Octave(-1),
        "x" => Typed::Octave(1),
        "c" => Typed::Velocity(-VELOCITY_STEP),
        "v" => Typed::Velocity(VELOCITY_STEP),
        "1" => Typed::Bend(-BEND),
        "2" => Typed::Bend(BEND),
        "3" => Typed::Modulation(0),
        "4" => Typed::Modulation(25),
        "5" => Typed::Modulation(50),
        "6" => Typed::Modulation(75),
        "7" => Typed::Modulation(100),
        "8" => Typed::Modulation(127),
        _ => return None,
    })
}

/// The letter drawn on the key `up` from the lowest C.
#[must_use]
pub fn letter(up: u8) -> Option<String> {
    LETTERS.get(usize::from(up)).map(|key| key.to_uppercase())
}

/// The key drawn on the pad `at` of its bank.
#[must_use]
pub fn pad_letter(at: usize) -> Option<String> {
    PADS.get(at).map(|key| key.to_uppercase())
}
