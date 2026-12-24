//! Notes and chords heard as they are entered, changed or pressed: each for a
//! moment on the piano that plays the chart, never while it plays. On at
//! first; [`Action::HearNotes`](crate::actions::Action::HearNotes) turns it
//! off, and it stays so from one song to the next, as who the chart is shown
//! for does.

use dioxus::prelude::*;
use notation_view::heard::Struck;

use crate::state::Keyflow;

/// The notes `struck` sounds of the chart `text`, which the page may show
/// `moved` semitones up for someone's instrument: heard as written.
#[must_use]
pub fn notes(text: &str, moved: i8, struck: &Struck) -> Vec<u8> {
    match struck {
        Struck::Notes(pitches) => pitches
            .iter()
            .filter_map(|pitch| u8::try_from(i16::from(*pitch) - i16::from(moved)).ok())
            .collect(),
        Struck::Chord { bar, quarters } => chord(text, *bar, *quarters).unwrap_or_default(),
    }
}

/// The chord on bar `bar` (from 1) of `text`, as playback voices it.
fn chord(text: &str, bar: u32, quarters: f64) -> Option<Vec<u8>> {
    let chart = keyflow_lang::text::chart::read_document(text).ok()?;
    let mut index = bar.checked_sub(1)? as usize;
    for drawn in keyflow_lang::edit::input::sections(&chart) {
        let bars = drawn.measures().len();
        if index < bars {
            let section = chart.sections.iter().position(|each| std::ptr::eq(each, drawn))?;
            return Some(chart_midi::chord_heard(&chart, section, index, quarters));
        }
        index -= bars;
    }
    None
}

impl Keyflow {
    /// `struck` heard for a moment, unless that is off or the chart plays
    /// (here, or in the session it follows).
    pub(crate) fn strike(self, struck: &Struck) {
        if !*self.hear_notes.peek() || *self.playhead.peek() >= 0.0 {
            return;
        }
        let Some(player) = self.player.peek().clone() else { return };
        let chart = self.chart.peek();
        // The page's own notes are the part's: as far from the chart's as
        // that part is.
        let part = self.shown_for.peek().part(&chart);
        let moved = part.and_then(Result::ok).map_or(0, |part| part.semitones);
        let notes = notes(&chart.text, moved, struck);
        drop(chart);
        if !notes.is_empty() {
            player.0.strike(&notes);
        }
    }
}

#[cfg(test)]
mod tests {
    use notation_view::heard::Struck;

    use super::notes;

    /// A part for a B flat (2 up), E flat (9 up) or F (7 up) instrument, and
    /// one for a capo (3 down): what is pressed on its page is heard as
    /// played, not as written; a chord is the chart's in every part.
    #[test]
    fn a_transposed_part_sounds_the_charts_own_pitches() {
        let chart = "Song\n120bpm 4/4 #C\n\nVS 2\nDm G7\n";
        for moved in [0, 2, 9, 7, -3] {
            let written = [60, 64, 67].map(|sounded: u8| sounded.checked_add_signed(moved).unwrap());
            assert_eq!(notes(chart, moved, &Struck::Notes(written.into())), [60, 64, 67], "{moved}");
            let chord = notes(chart, moved, &Struck::Chord { bar: 1, quarters: 0.0 });
            let mut classes: Vec<u8> = chord.iter().map(|pitch| pitch % 12).collect();
            classes.sort_unstable();
            classes.dedup();
            assert_eq!(classes, [2, 5, 9], "{moved}: D F A");
        }
    }
}
