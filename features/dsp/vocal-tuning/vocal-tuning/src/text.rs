//! A note as the one line of text its field holds:
//! `12.31 12.94 57.23 0.97` (start, end, sung, confidence), then only what's
//! asked of it, by name: `shift=-0.23 drift=0.5`.

use alloc::string::String;
use core::fmt::Write;

use crate::{Note, NoteEdit, NoteId};

pub(crate) fn encode(note: &Note) -> String {
    let mut text = String::new();
    let NoteEdit {
        shift,
        drift,
        vibrato,
        formant,
        transition_ms,
        gain,
        start,
        end,
    } = note.edit;
    let none = NoteEdit::NONE;
    let write = || -> core::fmt::Result {
        write!(
            text,
            "{} {} {} {}",
            short(note.start),
            short(note.end),
            short(note.sung),
            short(note.confidence)
        )?;
        for (name, value, unasked) in [
            ("shift", shift, none.shift),
            ("drift", drift, none.drift),
            ("vibrato", vibrato, none.vibrato),
            ("formant", formant, none.formant),
            ("transition_ms", transition_ms, none.transition_ms),
            ("gain", gain, none.gain),
            ("start", start, none.start),
            ("end", end, none.end),
        ] {
            if value != unasked {
                write!(text, " {name}={}", short(value))?;
            }
        }
        Ok(())
    };
    let mut write = write;
    write().expect("writing to a string can't fail");
    text
}

/// To a hundred-thousandth: 10 µs, or a thousandth of a cent.
pub(crate) fn short(value: f64) -> f64 {
    let scaled = value * 1e5;
    let whole = (scaled + if scaled < 0.0 { -0.5 } else { 0.5 }) as i64;
    whole as f64 / 1e5
}

/// The note `text` holds, or `None` when it isn't one. A name it doesn't
/// know (written by a newer version) is passed over.
pub(crate) fn decode(id: NoteId, text: &str) -> Option<Note> {
    let mut words = text.split_ascii_whitespace();
    let mut number = || words.next()?.parse::<f64>().ok();
    let (start, end, sung, confidence) = (number()?, number()?, number()?, number()?);
    let mut edit = NoteEdit::NONE;
    for word in words {
        let (name, value) = word.split_once('=')?;
        let value: f64 = value.parse().ok()?;
        match name {
            "shift" => edit.shift = value,
            "drift" => edit.drift = value,
            "vibrato" => edit.vibrato = value,
            "formant" => edit.formant = value,
            "transition_ms" => edit.transition_ms = value,
            "gain" => edit.gain = value,
            "start" => edit.start = value,
            "end" => edit.end = value,
            _ => {}
        }
    }
    Some(Note {
        id,
        start,
        end,
        sung,
        confidence,
        edit,
    })
}
