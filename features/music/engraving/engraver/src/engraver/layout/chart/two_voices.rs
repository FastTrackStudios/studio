//! Two voices on one beat: where a lower voice's note would be printed over
//! an upper voice's, it stands beside it instead.
//!
//! As MuseScore has it: a second is set head by head, its stems in one line;
//! a unison is one head with two stems when both notes are drawn with the
//! same one, else two heads side by side.

use super::MelodyNoteSegment;
use super::constants::TICKS_PER_QUARTER;
use super::types::melody_pitch_to_line_for_clef_and_key;
use crate::chart::ChartClef;

// In staff spaces.
const HEAD: f64 = 1.18;
const STEM: f64 = 0.12;
/// Between the heads of a unison that isn't one head.
const GAP: f64 = 0.15;
/// More, past the dot of the upper voice's note.
const DOT: f64 = 0.75;
/// More, for the lower note's own accidental to stand between the two heads.
const SIGN: f64 = 1.15;

/// A note's head as printed: hollow, and if it has a stem.
fn head(note: &MelodyNoteSegment) -> (bool, bool) {
    let beats = note.beats * if note.dotted { 2.0 / 3.0 } else { 1.0 };
    (beats > 1.5, beats < 3.5)
}

/// How far right of its beat `lower` stands, stems down, under (or over)
/// `upper`, stems up, in staff spaces. `signed`: `lower` prints an accidental.
fn beside(upper: &MelodyNoteSegment, lower: &MelodyNoteSegment, signed: bool, clef: ChartClef, key: i8) -> f64 {
    let lines = |note: &MelodyNoteSegment| -> Vec<i32> {
        note.heads()
            .into_iter()
            .map(|(pitch, octave)| melody_pitch_to_line_for_clef_and_key(pitch, octave, clef, key).0)
            .collect()
    };
    let (up, down) = (lines(upper), lines(lower));
    let steps = |apart: i32| up.iter().any(|line| down.iter().any(|other| (line - other).abs() == apart));
    let (second, unison) = (steps(1), steps(0));
    let sign = if signed { SIGN } else { 0.0 };
    let dot = sign + if upper.dotted { DOT } else { 0.0 };
    // One head is both notes', stems either way: the same place on the
    // staff may be two pitches (C and C♯).
    let one_head = up.len() == 1
        && down.len() == 1
        && upper.pitch == lower.pitch
        && head(upper) == head(lower)
        && head(upper).1
        && upper.dotted == lower.dotted;
    match (second, unison) {
        (false, true) if one_head => 0.0,
        (_, true) => HEAD + GAP + dot,
        // The lower voice's top under the upper's bottom: stems in one line.
        (true, false) if down.iter().max() < up.iter().min() => HEAD - STEM + dot,
        (true, false) => HEAD + GAP + dot,
        (false, false) => 0.0,
    }
}

/// The ticks of a bar where `lower`'s note stands beside one of `uppers`'
/// voices', and how far right, in staff spaces. `signed`: which of `lower`'s
/// notes print an accidental.
pub(super) fn aside(
    uppers: &[&[MelodyNoteSegment]],
    lower: &[MelodyNoteSegment],
    signed: &[bool],
    clef: ChartClef,
    key: i8,
) -> Vec<(i32, f64)> {
    let mut aside = Vec::new();
    for (idx, (tick, note)) in placed(lower).enumerate() {
        let signed = signed.get(idx).copied().unwrap_or(false);
        let by = uppers
            .iter()
            .flat_map(|upper| placed(upper))
            .filter(|(at, _)| (at - tick).abs() <= 1)
            .map(|(_, upper)| beside(upper, note, signed, clef, key))
            .fold(0.0, f64::max);
        if by > 0.0 {
            aside.push((tick, by));
        }
    }
    aside
}

/// A voice's notes and the ticks they start on.
fn placed(voice: &[MelodyNoteSegment]) -> impl Iterator<Item = (i32, &MelodyNoteSegment)> {
    voice.iter().scan(0.0, |beat, note| {
        let tick = (*beat * TICKS_PER_QUARTER).round() as i32;
        *beat += note.beats;
        Some((tick, note))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engraver::layout::tlayout::Accidental;

    fn note(pitch: &str, octave: u8, beats: f64) -> MelodyNoteSegment {
        MelodyNoteSegment {
            pitch: pitch.to_owned(),
            beats,
            dotted: (beats - 1.5).abs() < 0.01 || (beats - 3.0).abs() < 0.01,
            tie_from_previous: false,
            tie_to_next: false,
            is_rest: pitch == "r",
            slur_start: false,
            slur_stop: false,
            beam: (false, false),
            articulations: Vec::new(),
            octave: (pitch != "r").then_some(octave),
            accidental: Accidental::None,
            extra_pitches: Vec::new(),
            extra_pitch_modifiers: Vec::new(),
            tuplet: None,
        }
    }

    fn by(upper: MelodyNoteSegment, lower: MelodyNoteSegment) -> f64 {
        aside(&[&[upper]], &[lower], &[], ChartClef::Bass, 0)
            .first()
            .map_or(0.0, |(_, by)| *by)
    }

    #[test]
    fn a_unison_is_one_head_only_when_both_notes_have_the_same_one() {
        assert_eq!(by(note("E", 3, 1.0), note("E", 3, 1.0)), 0.0, "two quarters");
        assert_eq!(by(note("E", 3, 1.0), note("E", 3, 0.5)), 0.0, "a quarter, an eighth");
        assert!(by(note("E", 3, 1.0), note("E", 3, 2.0)) >= HEAD, "a half isn't a quarter");
        assert!(
            by(note("E", 3, 4.0), note("E", 3, 4.0)) >= HEAD,
            "whole notes have no stems to tell them by"
        );
        assert!(by(note("E", 3, 1.0), note("Eb", 3, 1.0)) >= HEAD, "two pitches");
        assert!(by(note("E", 3, 1.5), note("E", 3, 2.0)) > HEAD + DOT, "past the dot");
    }

    #[test]
    fn a_second_stands_beside_and_a_third_under() {
        assert!(
            (by(note("E", 3, 1.0), note("D", 3, 1.0)) - (HEAD - STEM)).abs() < 1e-9,
            "stems in one line"
        );
        assert!(by(note("D", 3, 1.0), note("E", 3, 1.0)) > HEAD, "crossed");
        assert_eq!(by(note("E", 3, 1.0), note("C", 3, 1.0)), 0.0);
        assert_eq!(by(note("r", 3, 1.0), note("E", 3, 1.0)), 0.0);
    }

    #[test]
    fn only_notes_that_start_together_stand_aside() {
        let upper = [note("E", 3, 1.0), note("F", 3, 1.0), note("G", 3, 2.0)];
        let lower = [note("C", 3, 1.0), note("E", 3, 1.5), note("G", 3, 1.5)];
        let found = aside(&[&upper], &lower, &[], ChartClef::Bass, 0);
        assert_eq!(found.iter().map(|(tick, _)| *tick).collect::<Vec<_>>(), [480]);
    }
}
