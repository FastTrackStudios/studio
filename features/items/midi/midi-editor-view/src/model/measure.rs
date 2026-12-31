//! Bars and beats over a MIDI item's ticks, by its ruler and the tempo map,
//! and the seconds a tick plays at (what a person's pointer carries).

use item::Item;
use tempo_map::{BarPosition, TempoMap};
use time::{Beats, Seconds};
use timebase::{Ruler, Timebase};

use super::TPQ;

/// How an item's content ticks fall on bars and beats.
///
/// - **The project's ruler**: content quarter note `q` is project quarter
///   note `start + (q - offset) / rate` (the item's start, less its offset,
///   at its rate), so the bars are the song's, wherever its tempo changes.
/// - **Its own ruler** (REAPER's "ignore project tempo"): its own meter,
///   counted from the content's start.
#[derive(Debug, Clone, PartialEq)]
pub struct Measure {
    map: TempoMap,
    /// The project quarter note the item starts on.
    start: f64,
    /// The content quarter note at the item's start.
    offset: f64,
    rate: f64,
    /// How many ticks later than the item's own the ticks asked about are.
    ahead: f64,
}

/// A line on the ruler: a bar's (beat 1) or a beat's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    pub ticks: f64,
    pub bar: i32,
    pub beat: i32,
}

impl Measure {
    /// `item`'s, on `tempo`.
    pub fn of(item: &Item, tempo: &TempoMap) -> Measure {
        match item.ruler.own_map() {
            Some(map) => Measure {
                map,
                start: 0.0,
                offset: 0.0,
                rate: 1.0,
                ahead: 0.0,
            },
            None => {
                let at = Seconds(item.position);
                Measure {
                    map: tempo.clone(),
                    start: tempo.beats_at(at).0,
                    offset: item.offset * tempo.tempo_at(at) / 60.0,
                    rate: if item.rate > 0.0 { item.rate } else { 1.0 },
                    ahead: 0.0,
                }
            }
        }
    }

    /// The same, for ticks `ahead` later than the item's own.
    #[must_use]
    pub fn ahead(self, ahead: i64) -> Measure {
        Measure {
            ahead: ahead as f64,
            ..self
        }
    }

    /// The ruler's quarter note at content tick `ticks`.
    pub fn beats_of(&self, ticks: f64) -> f64 {
        self.start + ((ticks - self.ahead) / TPQ - self.offset) / self.rate
    }

    /// The content tick at the ruler's quarter note `beats`.
    pub fn ticks_of(&self, beats: f64) -> f64 {
        (self.offset + (beats - self.start) * self.rate) * TPQ + self.ahead
    }

    /// The `by`th bar line after `ticks` (before, below zero), or beat
    /// line; the first tick when there are fewer before it.
    #[must_use]
    pub fn lines_on(&self, ticks: f64, by: i32, bars: bool) -> Option<f64> {
        let nth = by.unsigned_abs().checked_sub(1)? as usize;
        let wanted = |mark: &Mark| !bars || mark.beat == 1;
        if by < 0 {
            let before = self.marks(0.0, ticks - 0.5).into_iter().rev().filter(wanted).nth(nth);
            return Some(before.map_or(0.0, |mark| mark.ticks.max(0.0)));
        }
        // No bar is longer than 64 quarter notes.
        let far = ticks + f64::from(by) * 64.0 * TPQ * self.rate.max(1.0);
        self.marks(ticks + 0.5, far)
            .into_iter()
            .filter(wanted)
            .nth(nth)
            .map(|mark| mark.ticks)
    }

    /// How many ticks later than the item's own these ticks are.
    #[must_use]
    pub fn ticks_ahead(&self) -> i64 {
        self.ahead as i64
    }

    /// The bar and beat at content tick `ticks`.
    pub fn bar_at(&self, ticks: f64) -> BarPosition {
        self.map.bar_at_beats(Beats(self.beats_of(ticks).max(0.0)))
    }

    /// The bars from bar `first` to the one that ends past tick `to`, as a
    /// staff takes them; one too short to read ([`score_items::staff::SLIVER`])
    /// is left out.
    #[must_use]
    pub fn bars(&self, first: i32, to: f64) -> Vec<score_items::Bar> {
        let beats = |bar: i32| {
            self.map
                .beats_at_bar(BarPosition {
                    bar,
                    beat: 1,
                    fraction: 0.0,
                })
                .0
        };
        // Bounded, as `marks` is.
        (first..first + 20_000)
            .map(|number| {
                (
                    number,
                    self.ticks_of(beats(number)).round(),
                    self.ticks_of(beats(number + 1)).round(),
                )
            })
            .take_while(|(number, start, _)| *number == first || *start <= to)
            .filter(|(_, start, end)| (end - start) as i64 >= score_items::staff::SLIVER)
            .map(|(number, start, end)| {
                let at = self.map.seconds_at(Beats(beats(number))).0;
                let signature = self.map.signature_at(Seconds(at + 1e-6));
                score_items::Bar {
                    number,
                    start: start as i64,
                    length: (end - start) as i64,
                    meter: (signature.numerator, signature.denominator),
                    seconds: (start / TPQ, end / TPQ),
                }
            })
            .collect()
    }

    /// Every bar line and beat line from tick `from` to `to`, in order.
    pub fn marks(&self, from: f64, to: f64) -> Vec<Mark> {
        let mut marks = Vec::new();
        let first = self.bar_at(from).bar;
        let at = |bar: i32, beat: i32| self.ticks_of(self.map.beats_at_bar(BarPosition { bar, beat, fraction: 0.0 }).0);
        // Bounded: a bar is at least a 64th note of beats.
        for bar in first..first + 20_000 {
            let (start, next) = (at(bar, 1), at(bar + 1, 1));
            if start > to {
                break;
            }
            for beat in 1..=64 {
                let ticks = at(bar, beat);
                if ticks >= next - 0.5 {
                    break;
                }
                if (from..=to).contains(&ticks) {
                    marks.push(Mark { ticks, bar, beat });
                }
            }
        }
        marks
    }
}

/// Project seconds at which content tick `ticks` of `item` plays, its
/// timebase resolved to `timebase`: what a pointer over the roll carries
/// to everyone else. `None` for an item measured in seconds.
pub fn seconds_of(item: &Item, tempo: &TempoMap, timebase: Timebase, ticks: f64) -> Option<f64> {
    if item.ruler == Ruler::Time {
        return None;
    }
    item.placed(timebase)
        .time_of_content_beats(tempo, Beats(ticks / TPQ))
        .map(|at| at.0)
}

/// The content tick of `item` playing at project second `seconds`:
/// [`seconds_of`]'s inverse, for drawing someone else's pointer.
pub fn ticks_at(item: &Item, tempo: &TempoMap, timebase: Timebase, seconds: f64) -> Option<f64> {
    item.placed(timebase)
        .content_beats_at(tempo, Seconds(seconds))
        .map(|beats| beats.0 * TPQ)
}
