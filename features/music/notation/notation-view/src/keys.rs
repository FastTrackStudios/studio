//! The keys of the input modes: MuseScore's, onto keyflow-lang's note
//! input (`keyflow_lang::edit::input::Op`), which holds what each one does
//! (by note name, by duration, via syntax; Normal acts on the selection).
//!
//! OWNER #953 (key bindings): MuseScore's are the default, on the
//! recommendation. MuseScore has no keys for "input by duration" or for the
//! syntax mode; here they are Shift+N and Ctrl+T (one place to change).

use keyflow_lang::edit::{Mode, Op, Value};

/// Keys held with a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    pub shift: bool,
    /// Ctrl, or ⌘ on a Mac.
    pub ctrl: bool,
    pub alt: bool,
}

/// The operation `key` is in `mode`, if it is one. `key` is the key's name
/// as the window gives it (`a`, `A`, `ArrowUp`, `Escape`, ` `).
pub fn op_for(key: &str, held: Held, mode: Mode) -> Option<Op> {
    let input = mode.is_input();
    let letter = key.chars().next().filter(|_| key.chars().count() == 1);
    match (key, held.ctrl, held.alt) {
        // Into and out of the modes.
        ("n" | "N", false, false) if !held.shift => Some(Op::Mode(if mode == Mode::NoteName { Mode::Normal } else { Mode::NoteName })),
        ("n" | "N", false, false) => Some(Op::Mode(if mode == Mode::Duration { Mode::Normal } else { Mode::Duration })),
        ("t" | "T", true, false) => Some(Op::Mode(if mode == Mode::Syntax { Mode::Normal } else { Mode::Syntax })),
        ("Escape", _, _) if input => Some(Op::Escape),
        // Moving.
        ("ArrowRight", false, false) if input => Some(Op::Next),
        ("ArrowLeft", false, false) if input => Some(Op::Prev),
        ("ArrowRight", true, false) if input => Some(Op::NextBar),
        ("ArrowLeft", true, false) if input => Some(Op::PrevBar),
        ("Home", true, _) if input => Some(Op::First),
        ("End", true, _) if input => Some(Op::Last),
        // Pitch.
        ("ArrowUp" | "ArrowDown", false, false) if input => Some(Op::Semitone(key == "ArrowUp")),
        ("ArrowUp" | "ArrowDown", true, false) if input => Some(Op::Octave(key == "ArrowUp")),
        ("ArrowUp" | "ArrowDown", false, true) => Some(Op::Quality(key == "ArrowUp")),
        ("j" | "J", false, false) if input => Some(Op::Respell),
        // Duration: 1 a 64th … 5 a quarter … 7 a whole; `.` dotted.
        (_, false, false) if input && letter.is_some_and(|c| ('1'..='7').contains(&c)) => {
            Value::from_key(letter.and_then(|c| c.to_digit(10)).map_or(0, |d| d as u8)).map(Op::Duration)
        }
        (_, true, true) if input && letter.is_some_and(|c| ('1'..='4').contains(&c)) => {
            letter.and_then(|c| c.to_digit(10)).map(|d| Op::Voice(d as u8 - 1))
        }
        (_, false, true) if input && letter.is_some_and(|c| ('1'..='9').contains(&c)) => {
            letter.and_then(|c| c.to_digit(10)).map(|d| Op::Interval(d as i8))
        }
        ("3", true, false) if input => Some(Op::Triplet),
        (".", false, false) if input => Some(Op::Dot),
        ("w" | "W", false, false) if input => Some(if held.shift { Op::Longer } else { Op::Double }),
        ("q" | "Q", false, false) if input => Some(if held.shift { Op::Shorter } else { Op::Halve }),
        // Accidentals for the next note, a rest, a tie.
        ("-", false, false) if input => Some(Op::Accidental(-1)),
        ("+", false, false) if input => Some(Op::Accidental(1)),
        ("=", false, false) if input => Some(Op::Accidental(0)),
        ("0", false, false) if input => Some(Op::Rest),
        ("t" | "T", false, false) if input => Some(Op::Tie),
        ("Delete" | "Backspace", false, false) if input => Some(Op::Delete),
        // A–G a note (or chord symbol root); Shift+A–G added to the chord.
        (_, false, false) if input && letter.is_some_and(|c| ('a'..='g').contains(&c.to_ascii_lowercase())) => {
            let c = letter.map_or('C', |c| c.to_ascii_uppercase());
            Some(if held.shift { Op::AddToChord(c) } else { Op::Letter(c) })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Held = Held {
        shift: false,
        ctrl: false,
        alt: false,
    };
    const SHIFT: Held = Held {
        shift: true,
        ctrl: false,
        alt: false,
    };
    const CTRL: Held = Held {
        shift: false,
        ctrl: true,
        alt: false,
    };
    const ALT: Held = Held {
        shift: false,
        ctrl: false,
        alt: true,
    };

    #[test]
    fn n_shift_n_and_ctrl_t_go_into_each_mode_and_out() {
        assert_eq!(op_for("n", NONE, Mode::Normal), Some(Op::Mode(Mode::NoteName)));
        assert_eq!(op_for("n", NONE, Mode::NoteName), Some(Op::Mode(Mode::Normal)));
        assert_eq!(op_for("N", SHIFT, Mode::Normal), Some(Op::Mode(Mode::Duration)));
        assert_eq!(op_for("t", CTRL, Mode::Normal), Some(Op::Mode(Mode::Syntax)));
        assert_eq!(op_for("Escape", NONE, Mode::NoteName), Some(Op::Escape));
        assert_eq!(op_for("Escape", NONE, Mode::Normal), None, "Normal's Escape is the selection's");
    }

    #[test]
    fn in_note_input_letters_are_notes_and_digits_durations() {
        assert_eq!(op_for("c", NONE, Mode::NoteName), Some(Op::Letter('C')));
        assert_eq!(op_for("E", SHIFT, Mode::NoteName), Some(Op::AddToChord('E')));
        assert_eq!(op_for("5", NONE, Mode::NoteName), Some(Op::Duration(Value::Quarter)));
        assert_eq!(op_for("7", NONE, Mode::Duration), Some(Op::Duration(Value::Whole)));
        assert_eq!(op_for(".", NONE, Mode::NoteName), Some(Op::Dot));
        assert_eq!(op_for("0", NONE, Mode::NoteName), Some(Op::Rest));
        assert_eq!(op_for("t", NONE, Mode::NoteName), Some(Op::Tie));
        assert_eq!(op_for("-", NONE, Mode::NoteName), Some(Op::Accidental(-1)));
        assert_eq!(op_for("3", CTRL, Mode::NoteName), Some(Op::Triplet));
        assert_eq!(
            op_for(
                "2",
                Held {
                    shift: false,
                    ctrl: true,
                    alt: true
                },
                Mode::NoteName
            ),
            Some(Op::Voice(1))
        );
        assert_eq!(op_for("3", ALT, Mode::NoteName), Some(Op::Interval(3)));
    }

    #[test]
    fn arrows_move_and_pitch_in_note_input() {
        assert_eq!(op_for("ArrowRight", NONE, Mode::NoteName), Some(Op::Next));
        assert_eq!(op_for("ArrowLeft", CTRL, Mode::NoteName), Some(Op::PrevBar));
        assert_eq!(op_for("ArrowUp", NONE, Mode::NoteName), Some(Op::Semitone(true)));
        assert_eq!(op_for("ArrowDown", CTRL, Mode::NoteName), Some(Op::Octave(false)));
        assert_eq!(
            op_for("ArrowUp", ALT, Mode::Normal),
            Some(Op::Quality(true)),
            "a chord's quality, in any mode"
        );
    }

    #[test]
    fn in_normal_mode_letters_and_arrows_are_not_note_input() {
        for key in ["c", "5", "ArrowRight", "Delete", "0", "."] {
            assert_eq!(op_for(key, NONE, Mode::Normal), None, "{key}");
        }
    }
}
