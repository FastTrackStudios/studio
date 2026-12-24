//! The marks a note makes room for: a tremolo's strokes, which its stem is
//! lengthened for, and a ghost note's parentheses, which its accidental
//! stands clear of; and the way its stem was turned by hand. Lengths are in
//! spaces, from the middle of the head.

use kurbo::Point;
use peniko::Color;

use super::chord::StemDirection;
use crate::engraver::scene::paint::PaintCommand;

/// How long a stem is with nothing on it.
pub const STEM_LENGTH: f64 = 3.5;
/// How far a ghost note's left parenthesis reaches left of the head.
pub const GHOST_ROOM: f64 = 0.5;
/// Half a notehead's height.
const HALF_HEAD: f64 = 0.5;
/// The space free on both sides of the strokes.
const CLEAR: f64 = 1.0;
/// How tall one, two and three strokes are (Leland's `tremolo1` to `3`).
const STROKES: [f64; 3] = [0.76, 1.51, 2.27];

/// The marks of a note that change how it is laid out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoteMarks {
    /// A tremolo's strokes, 0 to 3.
    pub strokes: u8,
    /// In parentheses.
    pub ghost: bool,
    /// The way its stem goes, by hand.
    pub stem: Option<StemDirection>,
}

impl NoteMarks {
    /// Those among a melody note's articulations, by their names.
    #[must_use]
    pub fn named(names: &[String]) -> Self {
        let mut marks = Self::default();
        for name in names {
            match name.as_str() {
                "tremolo1" => marks.strokes = 1,
                "tremolo2" => marks.strokes = 2,
                "tremolo3" => marks.strokes = 3,
                "ghost" => marks.ghost = true,
                "stem-up" => marks.stem = Some(StemDirection::Up),
                "stem-down" => marks.stem = Some(StemDirection::Down),
                _ => {}
            }
        }
        marks
    }

    /// The room left of the head for an accidental `width` wide.
    #[must_use]
    pub fn accidental_room(self, width: f64) -> f64 {
        if self.ghost { width + GHOST_ROOM } else { width }
    }
}

/// How far a stem's flags hang from its end towards the head, beside the
/// strokes: past that they have curved out of the way (as MuseScore counts).
#[must_use]
pub fn flags_hang(flags: u8, up: bool) -> f64 {
    let one = if up { 2.0 } else { 1.5 };
    match flags {
        0 => 0.0,
        1 => one,
        _ => one + 0.5,
    }
}

/// How long the stem of a note with `strokes` is at least, `hang` of its end
/// taken by a flag or by beams; 0 with no strokes.
#[must_use]
pub fn stem_for(strokes: u8, hang: f64) -> f64 {
    strokes_height(strokes).map_or(0.0, |height| HALF_HEAD + CLEAR + height + CLEAR + hang)
}

/// `strokes` on the stem at `x` of the head at `head` (its middle, the one
/// nearest the stem's end), which ends at `end`: midway between the head and
/// what hangs from the end. All but `hang` are points.
#[must_use]
pub fn strokes_on_stem(strokes: u8, x: f64, head: f64, end: f64, hang: f64, spatium: f64) -> Option<PaintCommand> {
    let towards_end = (end - head).signum();
    let from = head + towards_end * HALF_HEAD * spatium;
    let to = end - towards_end * hang * spatium;
    strokes_at(strokes, Point::new(x, f64::midpoint(from, to)), spatium)
}

/// `strokes` centred on `at`, as over a note with no stem.
#[must_use]
pub fn strokes_at(strokes: u8, at: Point, spatium: f64) -> Option<PaintCommand> {
    let glyph = match strokes {
        0 => return None,
        1 => '\u{E220}',
        2 => '\u{E221}',
        _ => '\u{E222}',
    };
    Some(PaintCommand::glyph(glyph, at, spatium, Color::BLACK))
}

/// How tall `strokes` are; none with none.
fn strokes_height(strokes: u8) -> Option<f64> {
    let last = usize::from(strokes).min(STROKES.len()).checked_sub(1)?;
    Some(STROKES[last])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the strokes are drawn, up from the head, and the stem's end.
    fn placed(strokes: u8, hang: f64) -> (f64, f64) {
        let end = STEM_LENGTH.max(stem_for(strokes, hang));
        let Some(PaintCommand::Glyph { position, .. }) = strokes_on_stem(strokes, 0.0, 0.0, -end, hang, 1.0) else {
            panic!("strokes drawn")
        };
        (-position.y, end)
    }

    #[test]
    fn strokes_are_a_space_clear_of_the_head_and_of_flags_and_beams() {
        for strokes in 1..=3 {
            for hang in [0.0, 0.65, flags_hang(1, true), flags_hang(1, false), flags_hang(2, true)] {
                let (middle, end) = placed(strokes, hang);
                let half = strokes_height(strokes).expect("some") / 2.0;
                assert!(middle - half >= HALF_HEAD + CLEAR - 1e-9, "{strokes} strokes, {hang}: {middle}");
                assert!(
                    middle + half <= end - hang - CLEAR + 1e-9,
                    "{strokes} strokes, {hang}: {middle} of {end}"
                );
            }
        }
        assert_eq!(placed(1, 0.0), (2.0, STEM_LENGTH), "a quarter's stem has room for one");
    }

    #[test]
    fn a_ghost_note_s_accidental_makes_room_for_its_parenthesis() {
        let ghost = NoteMarks::named(&["ghost".to_owned(), "tremolo2".to_owned()]);
        assert_eq!((ghost.strokes, ghost.accidental_room(1.0)), (2, 1.0 + GHOST_ROOM));
        assert_eq!(NoteMarks::default().accidental_room(1.0), 1.0);
    }
}
