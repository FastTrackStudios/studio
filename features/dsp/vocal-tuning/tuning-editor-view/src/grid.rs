//! The grid notes are moved to in time: the arrangement's, on the song's own
//! bars. Its lines are the ones drawn.

use tempo_map::{BarPosition, TempoMap};
use time::{Beats, Seconds};

/// The nearest two lines are drawn, in pixels, as the arrangement's.
const LEAST: f64 = 14.0;
/// The steps a zoom chooses from, in quarter notes: a sixteenth is as fine
/// as a voice is placed.
const STEPS: [f64; 5] = [0.25, 0.5, 1.0, 2.0, 4.0];

/// A bar and the lines in it, in quarter notes.
struct Bar {
    start: f64,
    length: f64,
    step: f64,
    /// Pixels a quarter note.
    wide: f64,
}

impl Bar {
    /// The `bar`th, its lines `grid` apart; none, what `zoom` has room for.
    fn of(tempo: &TempoMap, bar: i32, grid: Option<f64>, zoom: f64) -> Bar {
        let start_of = |bar| {
            tempo.beats_at_bar(BarPosition {
                bar,
                beat: 1,
                fraction: 0.0,
            })
        };
        let start = start_of(bar);
        let length = start_of(bar + 1).0 - start.0;
        let wide = 60.0 / tempo.tempo_at(tempo.seconds_at(start)) * zoom;
        let step = grid.unwrap_or_else(|| STEPS.into_iter().find(|step| step * wide >= LEAST).unwrap_or(length));
        Bar {
            start: start.0,
            length,
            step: step.min(length),
            wide,
        }
    }
}

/// The line nearest `at`, in the song's seconds.
#[must_use]
pub fn nearest(tempo: &TempoMap, grid: Option<f64>, zoom: f64, at: f64) -> f64 {
    let at = Seconds(at.max(0.0));
    let bar = Bar::of(tempo, tempo.bar_at(at).bar, grid, zoom);
    let along = tempo.beats_at(at).0 - bar.start;
    let before = (along / bar.step).floor() * bar.step;
    let after = (before + bar.step).min(bar.length);
    let line = if along - before <= after - along { before } else { after };
    tempo.seconds_at(Beats(bar.start + line)).0
}

/// The lines inside the bars between two of the song's seconds, where
/// there's room for them.
#[must_use]
pub fn lines(tempo: &TempoMap, grid: Option<f64>, zoom: f64, (from, to): (f64, f64)) -> Vec<f64> {
    let mut out = Vec::new();
    for number in tempo.bar_at(Seconds(from.max(0.0))).bar.. {
        let bar = Bar::of(tempo, number, grid, zoom);
        if tempo.seconds_at(Beats(bar.start)).0 > to || bar.length * bar.wide < LEAST {
            break;
        }
        if bar.step * bar.wide >= LEAST {
            let count = (bar.length / bar.step - 1e-9).ceil() as usize;
            out.extend((1..count).map(|n| tempo.seconds_at(Beats(bar.start + n as f64 * bar.step)).0));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use tempo_map::TimeSignature;

    use super::*;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} is not {b}");
    }

    #[test]
    fn the_line_is_the_arrangements_or_what_the_zoom_has_room_for() {
        let tempo = TempoMap::constant(120.0, TimeSignature::new(4, 4));
        // An eighth is 25 px at 100 a second, a sixteenth 12.5.
        near(nearest(&tempo, None, 100.0, 0.3), 0.25);
        near(nearest(&tempo, None, 1000.0, 0.3), 0.25);
        near(nearest(&tempo, None, 1000.0, 0.36), 0.375);
        near(nearest(&tempo, None, 1.0, 1.2), 2.0);
        near(nearest(&tempo, Some(1.0 / 3.0), 100.0, 0.3), 1.0 / 3.0);
        near(nearest(&tempo, Some(f64::INFINITY), 100.0, 2.9), 2.0);
        near(nearest(&tempo, None, 100.0, -1.0), 0.0);
    }

    #[test]
    fn a_bar_that_isnt_whole_steps_ends_on_the_next_ones_line() {
        let tempo = TempoMap::constant(120.0, TimeSignature::new(7, 8));
        near(nearest(&tempo, Some(1.0), 100.0, 1.6), 1.5);
        near(nearest(&tempo, Some(1.0), 100.0, 1.7), 1.75);
        near(nearest(&tempo, Some(1.0), 100.0, 2.2), 2.25);
    }

    #[test]
    fn the_lines_drawn_are_the_ones_moved_to() {
        let tempo = TempoMap::constant(120.0, TimeSignature::new(4, 4));
        let drawn = lines(&tempo, None, 100.0, (0.0, 1.9));
        assert_eq!(drawn.len(), 7, "a bar's eighths: {drawn:?}");
        for line in drawn {
            near(nearest(&tempo, None, 100.0, line + 0.05), line);
        }
        assert!(lines(&tempo, Some(0.125), 100.0, (0.0, 1.9)).is_empty(), "too near to draw");
        assert!(lines(&tempo, None, 1.0, (0.0, 1e6)).is_empty());
    }
}
