//! Where the clicks fall: every beat of the song as a frame of the timeline,
//! worked out on the control side from the project's [`TempoMap`].
//!
//! The beats are the tempo map's own: bar `b`, beat `n` is
//! [`TempoMap::beats_at_bar`] (so a meter change starts a bar, and a bar is
//! counted in the meter's beats, eighths in 6/8), and its time is
//! [`TempoMap::seconds_at`]. Nothing here counts beats another way. The
//! song's clicks are listed up to the first downbeat after the last change
//! of tempo or meter; from there one tempo and one meter hold for ever, so
//! the rest is [`Steady`]: a first frame and a step. Before the start the
//! song's opening tempo and meter are counted back from frame 0.
//!
//! The processor reads a grid and never allocates: finding the first click
//! at or after a frame is a binary search in the list, or a division.

use tempo_map::{BarPosition, SAME_TIME, TempoMap};
use time::{Beats, SampleRate, Seconds};

/// One click: the frame it starts on, and whether it's a bar's first beat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Click {
    pub frame: i64,
    pub accent: bool,
}

/// One tempo and one meter: beat `k` from a downbeat at `from`, which is
/// beat 0. `k` may be negative.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Steady {
    /// The downbeat's place on the timeline, in frames: not rounded.
    pub from: f64,
    pub samples_per_beat: f64,
    pub beats_per_bar: u32,
}

impl Steady {
    /// The frame beat `k` starts on.
    fn frame(self, k: i64) -> i64 {
        frame_of(self.from + k as f64 * self.samples_per_beat)
    }

    fn click(self, k: i64) -> Click {
        Click {
            frame: self.frame(k),
            accent: k.rem_euclid(i64::from(self.beats_per_bar.max(1))) == 0,
        }
    }

    /// The first beat starting at or after `frame`, if it has beats at all.
    fn first_at_or_after(self, frame: i64) -> Option<i64> {
        if !(self.samples_per_beat.is_finite() && self.samples_per_beat > 0.0 && self.from.is_finite()) {
            return None;
        }
        let mut k = ((frame as f64 - self.from) / self.samples_per_beat).ceil() as i64;
        while self.frame(k) < frame {
            k += 1;
        }
        while self.frame(k - 1) >= frame {
            k -= 1;
        }
        Some(k)
    }
}

/// Where a click is in a [`Grid`]: counted back before the start, in the
/// song's list, or in its steady end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Beat `k` (below 0) of [`Grid::before`].
    Before(i64),
    /// The `n`th click listed.
    Listed(usize),
    /// Beat `k` (0 and on) of the steady end.
    Steady(i64),
}

/// Every click of a song, as frames.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    /// The song's clicks in order, from frame 0 up to (not including) the
    /// steady end's first.
    clicks: Vec<Click>,
    /// From the first downbeat after the last change: one tempo, one meter.
    steady: Steady,
    /// Before frame 0: the opening tempo and meter, counted back.
    before: Steady,
}

/// The frame a time in frames (not rounded) clicks on: the first at or
/// after it. A hair under a whole frame is that frame: `24_000.000_000_01`
/// from seconds × rate is frame 24,000, not 24,001.
pub(crate) fn frame_of(frames: f64) -> i64 {
    (frames - 1e-6).ceil() as i64
}

impl Grid {
    /// The click of a project with no tempo map: `bpm` in 4/4 from frame 0,
    /// at `rate`. Allocates nothing: the processor makes one per run while
    /// no project is followed.
    pub fn steady(bpm: f64, rate: SampleRate) -> Grid {
        let steady = Steady {
            from: 0.0,
            samples_per_beat: 60.0 * f64::from(rate.hz()) / bpm,
            beats_per_bar: 4,
        };
        Grid {
            clicks: Vec::new(),
            steady,
            before: steady,
        }
    }

    /// The clicks of `map` at `rate`. On the control side: it allocates,
    /// and costs a few tempo-map lookups a beat up to the last change.
    pub fn of(map: &TempoMap, rate: SampleRate) -> Grid {
        let hz = f64::from(rate.hz());
        let frames_at = |beats: f64| map.seconds_at(Beats(beats)).0 * hz;
        let at_bar = |bar: i32, beat: i32| map.beats_at_bar(BarPosition { bar, beat, fraction: 0.0 }).0;
        let steady_for = |from: f64, at: Seconds| {
            let signature = map.signature_at(at);
            Steady {
                from,
                samples_per_beat: signature.beat_length() * 60.0 / map.tempo_at(at) * hz,
                beats_per_bar: signature.numerator,
            }
        };
        // Past the last point, nothing changes again.
        let last_change = map.points().last().map_or(0.0, |point| map.beats_at(Seconds(point.at)).0);
        let mut clicks = Vec::new();
        let mut bar = 1;
        let steady = loop {
            let downbeat = at_bar(bar, 1);
            if downbeat >= last_change - SAME_TIME || bar == i32::MAX {
                break steady_for(frames_at(downbeat), Seconds(f64::INFINITY));
            }
            let next_bar = at_bar(bar + 1, 1);
            for beat in 1.. {
                let beats = at_bar(bar, beat);
                if beat > 1 && beats >= next_bar - SAME_TIME {
                    break;
                }
                clicks.push(Click {
                    frame: frame_of(frames_at(beats)),
                    accent: beat == 1,
                });
            }
            bar += 1;
        };
        Grid {
            clicks,
            steady,
            before: steady_for(0.0, Seconds(0.0)),
        }
    }

    /// The click at `place`.
    pub fn click(&self, place: Place) -> Click {
        match place {
            Place::Before(k) => self.before.click(k),
            Place::Listed(n) => self.clicks[n],
            Place::Steady(k) => self.steady.click(k),
        }
    }

    /// The click after the one at `place`.
    pub fn after(&self, place: Place) -> Place {
        match place {
            Place::Before(-1) => self.start(),
            Place::Before(k) => Place::Before(k + 1),
            Place::Listed(n) if n + 1 < self.clicks.len() => Place::Listed(n + 1),
            Place::Listed(_) => Place::Steady(0),
            Place::Steady(k) => Place::Steady(k + 1),
        }
    }

    /// The song's first click, on frame 0.
    fn start(&self) -> Place {
        if self.clicks.is_empty() {
            Place::Steady(0)
        } else {
            Place::Listed(0)
        }
    }

    /// The first click starting at or after `frame`; `None` for a grid
    /// with no beats (a tempo of 0). Real-time safe.
    pub fn first_at_or_after(&self, frame: i64) -> Option<Place> {
        if frame <= 0 {
            let k = self.before.first_at_or_after(frame)?;
            return Some(if k < 0 { Place::Before(k) } else { self.start() });
        }
        match self.clicks.last() {
            Some(last) if frame <= last.frame => Some(Place::Listed(self.clicks.partition_point(|click| click.frame < frame))),
            _ => self.steady.first_at_or_after(frame).map(|k| Place::Steady(k.max(0))),
        }
    }

    /// Every click from frame `from` up to (not on) `to`, in order.
    /// Real-time safe.
    pub fn between(&self, from: i64, to: i64) -> impl Iterator<Item = Click> + '_ {
        let mut place = self.first_at_or_after(from);
        core::iter::from_fn(move || {
            let here = place?;
            let click = self.click(here);
            if click.frame >= to {
                return None;
            }
            place = Some(self.after(here));
            Some(click)
        })
    }
}
