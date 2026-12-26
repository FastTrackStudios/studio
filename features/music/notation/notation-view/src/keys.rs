//! The chart's keys: MuseScore's, each a named action
//! ([`chart::ChartViewAction`]), and what each action is in the note
//! input modes (keyflow-lang's `Op`, which holds what each one does: by
//! note name, by duration, via syntax; Normal acts on the selection).
//!
//! In Session the keymap decides the keys (its `chart` context, the
//! factory's `chart.styx`, the same table as [`action_for`]); the view
//! keeps only what's typed into a field ([`is_typing`]). A view with no
//! keymap around it (Signal's chart, the web's sheet) reads its keys
//! with [`action_for`].
//!
//! OWNER #953 (key bindings): MuseScore's are the default, on the
//! recommendation. MuseScore has no keys for "input by duration" or for the
//! syntax mode; here they are M (or Shift+N) and Ctrl+T.

use std::borrow::Cow;

use chart::{Articulation, ChartViewAction as A, Enters, Push};
use keyflow_lang::edit::{Kind, Mode, Op, Value};

/// Keys held with a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    pub shift: bool,
    /// Ctrl, or ⌘ on a Mac.
    pub ctrl: bool,
    pub alt: bool,
}

/// `key` as the chart's table names it, `code` its place on the keyboard
/// (`Digit3`). Alt with a digit is read by the place: a Mac's Option types
/// another character there (Option+3 is `£`), and Shift does everywhere.
#[must_use]
pub fn named<'a>(key: &'a str, code: &str, held: Held) -> Cow<'a, str> {
    match code.strip_prefix("Digit") {
        Some(digit) if held.alt => Cow::Owned(digit.to_owned()),
        // ⌘⌥A types `å` on a Mac, Option+W `∑`: the letter by its place.
        None if held.alt && (held.ctrl || !held.shift) && !key.is_ascii() && code.starts_with("Key") => {
            Cow::Owned(code[3..].to_ascii_lowercase())
        }
        _ => Cow::Borrowed(key),
    }
}

/// The action `key` (its name as the window gives it: `a`, `A`,
/// `ArrowUp`, `Escape`) runs with `held`, as the factory's keymap binds
/// it in the `chart` context. None for a key the chart doesn't bind.
#[must_use]
pub fn action_for(key: &str, held: Held) -> Option<A> {
    let letter = key.chars().next().filter(|_| key.chars().count() == 1);
    // A character's Shift is in it (`N`, `+`); a named key's is held.
    let shift = held.shift && letter.is_none();
    if letter.is_some() {
        // With Ctrl and no Shift a letter's case says nothing (a window may
        // report Ctrl+K as `K`): the binding is the lower case's. With Shift
        // held too it's another chord (Ctrl+Shift+K), as the keymap reads it.
        let letter = letter?;
        // Alt+Shift and a digit: the interval below (0 the tenth).
        if held.alt && held.shift && !held.ctrl {
            return interval(letter).filter(|n| *n > 1).map(|n| A::AddInterval { interval: -n });
        }
        let lower = held.ctrl && !held.shift;
        return character(if lower { letter.to_ascii_lowercase() } else { letter }, held.ctrl, held.alt);
    }
    let way = |forward: bool| if forward { 1 } else { -1 };
    let forward = key == "ArrowRight";
    let up = key == "ArrowUp";
    match (key, held.ctrl, held.alt, shift) {
        ("Escape", false, false, false) => Some(A::LeaveChartInput),
        ("ArrowRight" | "ArrowLeft", false, false, true) => Some(A::ExtendChartSelection { by: way(forward) }),
        ("ArrowRight" | "ArrowLeft", false, false, false) => Some(A::StepChart { by: way(forward) }),
        ("ArrowRight" | "ArrowLeft", true, false, false) => Some(A::StepChartBar { by: way(forward) }),
        ("ArrowRight" | "ArrowLeft", true, false, true) => Some(A::ExtendChartSelectionBar { by: way(forward) }),
        ("Home", true, false, true) => Some(A::ExtendChartToFirst),
        ("End", true, false, true) => Some(A::ExtendChartToLast),
        ("Home", true, false, false) => Some(A::ChartToFirst),
        ("End", true, false, false) => Some(A::ChartToLast),
        ("ArrowUp" | "ArrowDown", false, false, false) => Some(A::StepPitch { up }),
        ("ArrowUp" | "ArrowDown", true, false, false) => Some(A::StepOctave { up }),
        ("ArrowUp" | "ArrowDown", false, true, true) => Some(A::StepDiatonic { up }),
        ("ArrowUp" | "ArrowDown", false, true, false) => Some(A::StepQuality { up }),
        ("Delete" | "Backspace", true, false, false) => Some(A::ChartRemoveBar),
        ("Delete" | "Backspace", false, false, false) => Some(A::ChartDelete),
        ("Insert", false, false, false) => Some(A::InsertBar),
        ("Insert", false, false, true) => Some(A::InsertBarBefore),
        ("Enter", false, false, false) => Some(A::RenameSection),
        _ => None,
    }
}

/// The interval digit `c` adds: 1 to 9 as they read, 0 a tenth.
fn interval(c: char) -> Option<i8> {
    match c.to_digit(10)? as i8 {
        0 => Some(10),
        n => Some(n),
    }
}

/// The action a character typed with Ctrl and Alt held or not runs.
fn character(c: char, ctrl: bool, alt: bool) -> Option<A> {
    let digit = c.to_digit(10).map(|d| d as u8);
    // H is B, as German names it.
    let note = match c.to_ascii_uppercase() {
        'H' => Some('B'),
        letter => ('A'..='G').contains(&letter).then_some(letter),
    };
    match (c, ctrl, alt) {
        ('n', false, false) => Some(A::NoteInputByName),
        ('N' | 'm', false, false) => Some(A::NoteInputByDuration),
        // Shift held too: Ctrl+I is the window's.
        ('I', true, false) => Some(A::ToggleRepitch),
        ('r' | 'R', false, false) => Some(A::RepeatNote),
        ('a', true, false) => Some(A::SelectWholeChart),
        ('a', true, true) => Some(A::SelectWholeChord),
        ('c', true, false) => Some(A::ChartCopy),
        ('x', true, false) => Some(A::ChartCut),
        ('v', true, false) => Some(A::ChartPaste),
        // Shift held too: Ctrl+W is the window's.
        ('Q', true, false) => Some(A::ChartPasteHalf),
        ('W', true, false) => Some(A::ChartPasteDouble),
        ('X', true, false) => Some(A::ChartSwap),
        // Shift held too: Ctrl+A, C and E are others.
        ('A'..='G', true, false) => Some(A::InsertNote { letter: c }),
        ('s', false, false) => Some(A::ToggleSlur),
        ('x' | 'X', false, false) => Some(A::FlipStem),
        ('S', false, false) => Some(A::ToggleChordMark {
            articulation: Articulation::Staccato,
        }),
        ('V', false, false) => Some(A::ToggleChordMark {
            articulation: Articulation::Accent,
        }),
        ('O', false, false) => Some(A::ToggleChordMark {
            articulation: Articulation::Marcato,
        }),
        ('t', true, false) => Some(A::NoteInputViaSyntax),
        ('j' | 'J', false, false) => Some(A::RespellNote),
        ('y' | 'Y', false, false) => Some(A::SwitchNoteTarget),
        ('2'..='9', true, false) => digit.map(|notes| A::MakeTuplet { notes }),
        ('1'..='4', true, true) => digit.map(|voice| A::SetVoice { voice }),
        ('0'..='9', false, true) => interval(c).map(|interval| A::AddInterval { interval }),
        ('1'..='7', false, false) => digit.map(|digit| A::ChartDigit { digit }),
        ('0', false, false) => Some(A::EnterRest),
        ('.', false, false) => Some(A::ToggleDot),
        ('w', false, false) => Some(A::DoubleDuration),
        ('w', false, true) => Some(A::ExtendToNextNote),
        ('W', false, false) => Some(A::LengthenNote),
        ('q', false, false) => Some(A::HalveDuration),
        ('Q', false, false) => Some(A::ShortenNote),
        ('-', false, false) => Some(A::SetAccidental { by: -1 }),
        ('+', false, false) => Some(A::SetAccidental { by: 1 }),
        ('=', false, false) => Some(A::SetAccidental { by: 0 }),
        ('t' | 'T', false, false) => Some(A::ToggleTie),
        ('k', true, false) => Some(A::TypeChord),
        ('k' | 'K', false, false) => Some(A::TypeKeyChange),
        ('l', true, false) => Some(A::TypeWords),
        ('e', true, false) => Some(A::TypeCue),
        ('d', true, false) => Some(A::TypeDynamic),
        ('\'', false, false) => Some(A::TogglePush { by: Push::Eighth }),
        ('"', false, false) => Some(A::TogglePush { by: Push::Sixteenth }),
        ('/', false, false) => Some(A::ToggleSpelling),
        (_, false, false) => note.map(|letter| {
            if c.is_uppercase() {
                A::AddToChord { letter }
            } else {
                A::ChartLetter { letter }
            }
        }),
        _ => None,
    }
}

/// Whether a key with `held` is the field's while something is typed (a
/// chord, a key, words, a name, Keyflow syntax): any key without Ctrl, Alt
/// or ⌘ (a character, Space, Tab, Backspace, Enter, Escape; an arrow does
/// nothing there). A key with them goes to the keymap (Ctrl+T out of the
/// syntax mode).
#[must_use]
pub fn is_typing(held: Held) -> bool {
    !held.ctrl && !held.alt
}

/// What a field open on the page reads `name` with `held` as: the key
/// itself when it's typed ([`is_typing`]), [`SELECT_ALL`] for Ctrl+A (⌘A),
/// else None (the keymap's).
#[must_use]
pub fn field_key(name: &str, held: Held) -> Option<&str> {
    if is_typing(held) && held.shift && matches!(name, " " | "Tab") {
        Some(if name == "Tab" { BACK_A_BAR } else { BACK })
    } else if is_typing(held) {
        Some(name)
    } else if held.ctrl && !held.alt && name.eq_ignore_ascii_case("a") {
        Some(SELECT_ALL)
    } else {
        None
    }
}

/// Text pasted into a field: this, then the text, given as a key.
pub const PASTED: &str = "Paste:";

/// Ctrl+A in a field: what's typed selected, so the next key replaces it.
pub const SELECT_ALL: &str = "SelectAll";

/// Shift+Space in a field: the place before this one (a chord's beat, a
/// syllable); a space where words are typed.
pub const BACK: &str = "Back";

/// Shift+Tab in a field: the bar before this one.
pub const BACK_A_BAR: &str = "BackABar";

/// What `action` is while duration mode enters `kind`, where its keys mean
/// something of its own: a digit is a degree (of a rhythm, a length still),
/// the arrows go along the scale, and - and + are half steps.
#[must_use]
pub fn by_degree(action: A, kind: Kind) -> A {
    match action {
        A::ChartDigit { digit } if kind != Kind::Rhythms => A::EnterDegree { degree: digit, octave: 0 },
        A::StepPitch { up } => A::StepDiatonic { up },
        A::SetAccidental { by } if by != 0 => A::StepPitch { up: by > 0 },
        other => other,
    }
}

/// What `action` is in the note input modes, in `mode`; None when it isn't
/// theirs there (Normal mode's own: the selection's). Into and out of the
/// modes, and a chord's quality, are in any mode.
#[must_use]
pub fn op_for(action: A, mode: Mode) -> Option<Op> {
    let toggled = |into: Mode| Op::Mode(if mode == into { Mode::Normal } else { into });
    let input = mode.is_input();
    match action {
        A::NoteInputByName => Some(toggled(Mode::NoteName)),
        A::NoteInputByDuration => Some(toggled(Mode::Duration)),
        A::NoteInputViaSyntax => Some(toggled(Mode::Syntax)),
        A::NoteInputByDegree { enters } => Some(Op::ByDegree(match enters {
            Enters::Notes => Kind::Notes,
            Enters::Chords => Kind::Chords,
            Enters::Rhythms => Kind::Rhythms,
        })),
        A::StepQuality { up } => Some(Op::Quality(up)),
        _ if !input => None,
        A::LeaveChartInput => Some(Op::Escape),
        A::StepChart { by } | A::ExtendChartSelection { by } => Some(if by >= 0 { Op::Next } else { Op::Prev }),
        A::StepChartBar { by } | A::ExtendChartSelectionBar { by } => Some(if by >= 0 { Op::NextBar } else { Op::PrevBar }),
        A::ChartToFirst | A::ExtendChartToFirst => Some(Op::First),
        A::ChartToLast | A::ExtendChartToLast => Some(Op::Last),
        A::StepPitch { up } => Some(Op::Semitone(up)),
        A::StepOctave { up } => Some(Op::Octave(up)),
        A::StepDiatonic { up } => Some(Op::Diatonic(up)),
        A::RepeatNote => Some(Op::Repeat),
        A::ToggleRepitch => Some(Op::Repitch),
        A::RespellNote => Some(Op::Respell),
        A::ChartDigit { digit } | A::ChooseLength { digit } => Value::from_key(digit).map(Op::Duration),
        A::EnterDegree { degree, octave } => Some(Op::Degree { degree, octave }),
        A::EnterShape { degree, shape, sign } => Some(Op::Shape {
            degree,
            quality: shape.map(chart::ChordShape::quality),
            sign,
        }),
        A::SetVoice { voice } => (1..=4).contains(&voice).then(|| Op::Voice(voice - 1)),
        A::AddInterval { interval } => Some(Op::Interval(interval)),
        A::MakeTuplet { notes } => (2..=9).contains(&notes).then_some(Op::Tuplet(notes)),
        A::ToggleDot => Some(Op::Dot),
        A::DoubleDuration => Some(Op::Double),
        A::HalveDuration => Some(Op::Halve),
        A::LengthenNote => Some(Op::Longer),
        A::ShortenNote => Some(Op::Shorter),
        A::SetAccidental { by } => Some(Op::Accidental(by.clamp(-1, 1))),
        A::EnterRest => Some(Op::Rest),
        A::EnterSpace => Some(Op::Space),
        A::ToggleTie => Some(Op::Tie),
        A::ChartDelete => Some(Op::Delete),
        A::ChartLetter { letter } => Some(Op::Letter(letter.to_ascii_uppercase())),
        A::AddToChord { letter } => Some(Op::AddToChord(letter.to_ascii_uppercase())),
        A::InsertNote { letter } => Some(Op::Insert(letter.to_ascii_uppercase())),
        A::EnterPitch { note, add } => (note <= 127).then_some(Op::Midi { note, add }),
        // Normal mode's, whatever the mode: the selection's.
        A::SelectWholeChart
        | A::SelectWholeChord
        | A::SelectSimilarNotes
        | A::SelectSimilarInRange
        | A::ExchangeVoices
        | A::ChartCopy
        | A::ChartCut
        | A::ChartPaste
        | A::ChartPasteHalf
        | A::ChartPasteDouble
        | A::ChartSwap
        | A::ToggleSlur
        | A::ToggleBeam
        | A::ToggleTenuto
        | A::ToggleNoteMark { .. }
        | A::AddGraceNote
        | A::FlipStem
        | A::SwitchNoteTarget
        | A::ChartRemoveBar
        | A::TypeChord
        | A::TypeKeyChange
        | A::TypeWords
        | A::TypeCue
        | A::TypeFrets
        | A::TypeDynamic
        | A::ToggleChordMark { .. }
        | A::ToggleSpelling
        | A::RegroupRhythms
        | A::ExtendToNextNote
        | A::TogglePush { .. }
        | A::InsertBar
        | A::InsertBarBefore
        | A::RenameSection => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_ctrl_letter_is_its_binding_whatever_its_case() {
        let ctrl = super::Held {
            ctrl: true,
            ..super::Held::default()
        };
        assert_eq!(super::action_for("K", ctrl), super::action_for("k", ctrl));
        assert_eq!(super::action_for("k", ctrl), Some(super::A::TypeChord));
        // Shift held too: Ctrl+Shift+K, another chord, which the keymap
        // doesn't bind in the chart.
        let ctrl_shift = super::Held { shift: true, ..ctrl };
        assert_eq!(super::action_for("K", ctrl_shift), None);
        assert_eq!(super::action_for("I", ctrl_shift), Some(super::A::ToggleRepitch));
        assert_eq!(super::action_for("I", ctrl), None, "Ctrl+I is the window's, whatever its case");
    }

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

    /// What `key` does in `mode`, as the view's keys and the op together.
    fn op(key: &str, held: Held, mode: Mode) -> Option<Op> {
        op_for(action_for(key, held)?, mode)
    }

    #[test]
    fn n_shift_n_and_ctrl_t_go_into_each_mode_and_out() {
        assert_eq!(op("n", NONE, Mode::Normal), Some(Op::Mode(Mode::NoteName)));
        assert_eq!(op("n", NONE, Mode::NoteName), Some(Op::Mode(Mode::Normal)));
        assert_eq!(op("N", SHIFT, Mode::Normal), Some(Op::Mode(Mode::Duration)));
        assert_eq!(op("t", CTRL, Mode::Normal), Some(Op::Mode(Mode::Syntax)));
        assert_eq!(op("Escape", NONE, Mode::NoteName), Some(Op::Escape));
        assert_eq!(op("Escape", NONE, Mode::Normal), None, "Normal's Escape is the selection's");
    }

    #[test]
    fn in_note_input_letters_are_notes_and_digits_durations() {
        assert_eq!(op("c", NONE, Mode::NoteName), Some(Op::Letter('C')));
        assert_eq!(op("E", SHIFT, Mode::NoteName), Some(Op::AddToChord('E')));
        assert_eq!(op("5", NONE, Mode::NoteName), Some(Op::Duration(Value::Quarter)));
        assert_eq!(op("7", NONE, Mode::Duration), Some(Op::Duration(Value::Whole)));
        assert_eq!(op(".", NONE, Mode::NoteName), Some(Op::Dot));
        assert_eq!(op("0", NONE, Mode::NoteName), Some(Op::Rest));
        assert_eq!(op("t", NONE, Mode::NoteName), Some(Op::Tie));
        assert_eq!(op("-", NONE, Mode::NoteName), Some(Op::Accidental(-1)));
        assert_eq!(op("3", CTRL, Mode::NoteName), Some(Op::Tuplet(3)));
        assert_eq!(
            op(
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
        assert_eq!(op("3", ALT, Mode::NoteName), Some(Op::Interval(3)));
    }

    #[test]
    fn a_mac_s_option_digits_are_intervals_above_and_below() {
        let alt_shift = Held { shift: true, ..ALT };
        // Option+3 types `£`, Option+Shift+3 `‹`: read by the key's place.
        assert_eq!(op(&named("£", "Digit3", ALT), ALT, Mode::NoteName), Some(Op::Interval(3)));
        assert_eq!(
            op(&named("‹", "Digit3", alt_shift), alt_shift, Mode::NoteName),
            Some(Op::Interval(-3))
        );
        assert_eq!(op(&named("º", "Digit0", ALT), ALT, Mode::NoteName), Some(Op::Interval(10)));
        assert_eq!(op("1", alt_shift, Mode::NoteName), None, "a unison below is the one above");
        // Without Alt a digit's key is what it types.
        assert_eq!(named("#", "Digit3", SHIFT), "#");
        assert_eq!(named("a", "KeyA", ALT), "a");
    }

    #[test]
    fn a_midi_key_is_entered_in_note_input_and_is_nothing_in_normal_mode() {
        let key = A::EnterPitch { note: 60, add: true };
        assert_eq!(op_for(key, Mode::NoteName), Some(Op::Midi { note: 60, add: true }));
        assert_eq!(op_for(key, Mode::Normal), None);
    }

    #[test]
    fn h_m_r_and_the_diatonic_step_are_musescores() {
        assert_eq!(op("h", NONE, Mode::NoteName), Some(Op::Letter('B')));
        assert_eq!(op("H", SHIFT, Mode::NoteName), Some(Op::AddToChord('B')));
        assert_eq!(op("m", NONE, Mode::Normal), Some(Op::Mode(Mode::Duration)));
        assert_eq!(op("r", NONE, Mode::NoteName), Some(Op::Repeat));
        assert_eq!(op("I", Held { shift: true, ..CTRL }, Mode::NoteName), Some(Op::Repitch));
        assert_eq!(op("C", Held { shift: true, ..CTRL }, Mode::NoteName), Some(Op::Insert('C')));
        assert_eq!(op("ArrowUp", Held { shift: true, ..ALT }, Mode::NoteName), Some(Op::Diatonic(true)));
    }

    #[test]
    fn arrows_move_and_pitch_in_note_input() {
        assert_eq!(op("ArrowRight", NONE, Mode::NoteName), Some(Op::Next));
        assert_eq!(op("ArrowLeft", CTRL, Mode::NoteName), Some(Op::PrevBar));
        assert_eq!(op("ArrowUp", NONE, Mode::NoteName), Some(Op::Semitone(true)));
        assert_eq!(op("ArrowDown", CTRL, Mode::NoteName), Some(Op::Octave(false)));
        assert_eq!(
            op("ArrowUp", ALT, Mode::Normal),
            Some(Op::Quality(true)),
            "a chord's quality, in any mode"
        );
        assert_eq!(
            op("ArrowRight", SHIFT, Mode::NoteName),
            Some(Op::Next),
            "Shift doesn't extend in note input"
        );
    }

    #[test]
    fn in_normal_mode_letters_and_arrows_are_not_note_input() {
        for key in ["c", "5", "ArrowRight", "Delete", "0", "."] {
            assert_eq!(op(key, NONE, Mode::Normal), None, "{key}");
        }
    }

    #[test]
    fn every_key_of_the_chart_names_an_action_and_typing_is_the_fields() {
        assert_eq!(action_for("k", CTRL), Some(A::TypeChord));
        assert_eq!(action_for("Insert", NONE), Some(A::InsertBar));
        assert_eq!(action_for("Delete", CTRL), Some(A::ChartRemoveBar));
        assert_eq!(action_for("x", NONE), Some(A::FlipStem));
        assert_eq!(action_for("z", NONE), None, "not the chart's: the window's");
        assert!(is_typing(NONE) && is_typing(SHIFT));
        assert!(!is_typing(CTRL), "Ctrl+T leaves the syntax mode: the keymap's");
        assert!(!is_typing(ALT));
    }
}
