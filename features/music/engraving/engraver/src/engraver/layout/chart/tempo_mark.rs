//! The tempo mark, `♩ = 96`: the header's and the one over a bar where the
//! tempo changes. One drawing for both.

use kurbo::Point;
use peniko::Color;

use crate::engraver::scene::paint::{FontStyle, FontWeight, PaintCommand, TextAnchor};

const NOTE_QUARTER_UP: char = '\u{eca5}';
const AUGMENTATION_DOT: char = '\u{ecb7}';

/// Leland's `metNoteQuarterUp`, in its own staff spaces: how wide it is and
/// how far its head reaches below the glyph's origin.
const NOTE_WIDTH: f64 = 1.7;
const NOTE_DESCENT: f64 = 0.69;
/// Leland's `metAugmentationDot`, the same way.
const DOT_WIDTH: f64 = 0.62;

/// A tempo as a musician reads it: the note that carries the beat, and how
/// many of them a minute holds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TempoMark {
    /// The beat is a dotted quarter (6/8, 9/8, 12/8), not a quarter.
    pub(super) dotted: bool,
    /// Beats a minute, as printed.
    pub(super) beats: f64,
}

impl TempoMark {
    /// The mark for `bpm` quarter notes a minute, which is how a chart keeps
    /// every tempo, in `time_signature`. Compound meters are felt, and
    /// printed, in dotted quarters.
    pub(super) fn of(bpm: f64, (numerator, denominator): (u8, u8)) -> Self {
        let dotted = denominator == 8 && numerator > 3 && numerator % 3 == 0;
        Self {
            dotted,
            beats: if dotted { bpm * 2.0 / 3.0 } else { bpm },
        }
    }

    /// `= 96`; a tempo that is no whole number keeps one decimal, unless it
    /// is within rounding of one.
    pub(super) fn text(self) -> String {
        let tenths = (self.beats * 10.0).round() / 10.0;
        if (tenths - tenths.round()).abs() < 0.05 {
            format!("= {tenths:.0}")
        } else {
            format!("= {tenths:.1}")
        }
    }

    /// The mark with its text baseline starting at `at`, the note's head
    /// resting on that baseline, and how wide it is.
    pub(super) fn paints(self, at: Point, text_size: f64) -> (Vec<PaintCommand>, f64) {
        // The note's staff space, for a stem half as high again as the
        // figures.
        let space = text_size * 0.3;
        let origin = Point::new(at.x, at.y - NOTE_DESCENT * space);
        let mut paints = vec![PaintCommand::glyph(NOTE_QUARTER_UP, origin, space, Color::BLACK)];
        let mut x = at.x + NOTE_WIDTH * space;
        if self.dotted {
            x += 0.4 * space;
            paints.push(PaintCommand::glyph(AUGMENTATION_DOT, Point::new(x, origin.y), space, Color::BLACK));
            x += DOT_WIDTH * space;
        }
        x += text_size * 0.3;
        let text = self.text();
        let width = text.chars().count() as f64 * text_size * 0.56;
        paints.push(PaintCommand::Text {
            text,
            font_family: "FreeSans".to_string(),
            font_size: text_size,
            position: Point::new(x, at.y),
            color: Color::BLACK,
            anchor: TextAnchor::Start,
            weight: FontWeight::Bold,
            style: FontStyle::Normal,
        });
        (paints, x + width - at.x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compound_meters_read_in_dotted_quarters() {
        let mark = TempoMark::of(108.0, (6, 8));
        assert!(mark.dotted);
        assert_eq!(mark.text(), "= 72");
        for simple in [(4, 4), (3, 4), (3, 8), (7, 8), (2, 2)] {
            assert_eq!(
                TempoMark::of(108.0, simple),
                TempoMark {
                    dotted: false,
                    beats: 108.0
                },
                "{simple:?}"
            );
        }
    }

    #[test]
    fn a_tempo_between_whole_numbers_keeps_a_decimal() {
        assert_eq!(TempoMark::of(100.0, (12, 8)).text(), "= 66.7");
        assert_eq!(TempoMark::of(72.98, (4, 4)).text(), "= 73");
        assert_eq!(TempoMark::of(72.5, (4, 4)).text(), "= 72.5");
    }

    #[test]
    fn the_head_rests_on_the_text_baseline() {
        let (paints, width) = TempoMark::of(96.0, (4, 4)).paints(Point::new(10.0, 50.0), 12.0);
        let PaintCommand::Glyph { position, size, .. } = &paints[0] else {
            panic!("the note comes first");
        };
        assert!((position.y + NOTE_DESCENT * size - 50.0).abs() < 1e-9);
        assert!(width > 30.0 && width < 60.0, "{width}");
    }
}
