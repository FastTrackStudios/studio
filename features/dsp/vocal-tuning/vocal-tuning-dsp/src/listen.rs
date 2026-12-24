//! Hearing a take: where it's voiced, and every period of the voice.

use pitch_detection_dsp::swift_f0::{F0Frame, FRAME_SECONDS, SwiftF0};

use crate::{marks, to_midi};

/// Seconds between points of [`Heard::curve`].
pub const CURVE_HOP: f64 = 0.005;

/// One period of the voice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    /// Where it is, in samples: near its loudest instant.
    pub at: f64,
    /// From here to the next, in samples, as the waveform repeats.
    pub period: f64,
    /// How like the next period it is: 1 the same, 0 not at all.
    pub clarity: f32,
}

/// A stretch sung without a break, as its marks (two or more, in order).
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub marks: Vec<Mark>,
}

impl Run {
    /// Its first and last mark, in samples.
    pub fn span(&self) -> (f64, f64) {
        (self.marks[0].at, self.marks[self.marks.len() - 1].at)
    }
}

/// What was heard in a take: all there is to know of it for tuning. The
/// same recording is always heard the same.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    pub rate: f64,
    /// The take's length, in samples.
    pub frames: usize,
    pub runs: Vec<Run>,
    /// The pitch every [`CURVE_HOP`] seconds, as a MIDI note number; NaN
    /// where nothing's sung.
    pub curve: Vec<f32>,
    /// Loudness beside it, in decibels.
    pub loudness: Vec<f32>,
    /// The tracker's own frames, [`FRAME_SECONDS`] apart.
    pub frames_16ms: Vec<F0Frame>,
}

impl Heard {
    /// Which way of hearing this is: raise it with any change (here, in the
    /// marks or in the tracker) that hears a recording differently. What was
    /// heard before and kept is then heard again.
    pub const VERSION: u32 = 1;

    /// Hear `samples` (one voice, mixed to one channel) at `rate`. Takes a
    /// few seconds for a few minutes: never on the audio thread.
    pub fn listen(samples: &[f32], rate: f64) -> Heard {
        let frames = SwiftF0::new().track(samples, rate);
        Heard::from_track(samples, rate, frames)
    }

    /// Hear `samples` with a pitch track already made of them.
    pub fn from_track(samples: &[f32], rate: f64, frames: Vec<F0Frame>) -> Heard {
        let runs: Vec<Run> = marks::runs(samples, rate, &frames);
        let points = (samples.len() as f64 / rate / CURVE_HOP) as usize + 1;
        let mut curve = vec![f32::NAN; points];
        for run in &runs {
            draw(run, rate, &mut curve);
        }
        let loudness = loudness(samples, rate, points);
        Heard {
            rate,
            frames: samples.len(),
            runs,
            curve,
            loudness,
            frames_16ms: frames,
        }
    }

    /// The same take, its frames counted at another rate (a recording heard
    /// at its own and played at the engine's).
    pub fn at_rate(&self, rate: f64) -> Heard {
        let scale = rate / self.rate;
        if scale == 1.0 {
            return self.clone();
        }
        let moved = |mark: &Mark| Mark {
            at: mark.at * scale,
            period: mark.period * scale,
            ..*mark
        };
        Heard {
            rate,
            frames: (self.frames as f64 * scale).round() as usize,
            runs: self
                .runs
                .iter()
                .map(|run| Run {
                    marks: run.marks.iter().map(moved).collect(),
                })
                .collect(),
            ..self.clone()
        }
    }

    /// The take's length in seconds.
    pub fn seconds(&self) -> f64 {
        self.frames as f64 / self.rate
    }

    /// The pitch sung at a second of the take, as a MIDI note number.
    pub fn pitch_at(&self, seconds: f64) -> Option<f64> {
        let at = seconds / CURVE_HOP;
        let below = at.max(0.0) as usize;
        let near = |n: usize| self.curve.get(n).copied().filter(|pitch| !pitch.is_nan()).map(f64::from);
        match (near(below), near(below + 1)) {
            (Some(a), Some(b)) => Some(a + (b - a) * (at - below as f64)),
            (one, other) => one.or(other),
        }
    }

    /// The curve's point at a sample of the recording.
    pub(crate) fn point(&self, sample: f64) -> usize {
        ((sample / self.rate / CURVE_HOP).max(0.0) as usize).min(self.curve.len() - 1)
    }

    pub(crate) fn loudness_at(&self, sample: f64) -> f32 {
        self.loudness[self.point(sample)]
    }

    /// How sure the tracker was between two seconds of the take, 0 to 1:
    /// its frames' mean.
    pub(crate) fn confidence(&self, from: f64, to: f64) -> f64 {
        let first = (from / FRAME_SECONDS).round() as usize;
        let last = ((to / FRAME_SECONDS).round() as usize).max(first + 1);
        let frames = self.frames_16ms.get(first..last.min(self.frames_16ms.len())).unwrap_or(&[]);
        if frames.is_empty() {
            return 0.0;
        }
        frames.iter().map(|frame| f64::from(frame.confidence)).sum::<f64>() / frames.len() as f64
    }
}

/// A run's pitch into the curve. Each period's length is smoothed with its
/// neighbours', so one odd period isn't a jump in pitch.
fn draw(run: &Run, rate: f64, curve: &mut [f32]) {
    let marks = &run.marks;
    let pitch: Vec<f64> = (0..marks.len())
        .map(|n| {
            let mut near: Vec<f64> = marks[n.saturating_sub(2)..(n + 3).min(marks.len())]
                .iter()
                .map(|mark| mark.period)
                .collect();
            near.sort_by(f64::total_cmp);
            // The middle of five, or the mean of the middle three of them.
            let middle = if near.len() == 5 { &near[1..4] } else { &near[..] };
            to_midi(rate * middle.len() as f64 / middle.iter().sum::<f64>())
        })
        .collect();
    let (from, to) = run.span();
    let step = CURVE_HOP * rate;
    let mut n = 0;
    for point in (from / step).ceil() as usize..=(to / step) as usize {
        let at = point as f64 * step;
        while n + 2 < marks.len() && marks[n + 1].at <= at {
            n += 1;
        }
        let along = ((at - marks[n].at) / (marks[n + 1].at - marks[n].at)).clamp(0.0, 1.0);
        if let Some(place) = curve.get_mut(point) {
            *place = (pitch[n] + (pitch[n + 1] - pitch[n]) * along) as f32;
        }
    }
}

/// The level of 20 ms around each point, in decibels.
fn loudness(samples: &[f32], rate: f64, points: usize) -> Vec<f32> {
    let half = (0.01 * rate) as usize;
    (0..points)
        .map(|point| {
            let centre = (point as f64 * CURVE_HOP * rate) as usize;
            let near = &samples[centre.saturating_sub(half).min(samples.len())..(centre + half).min(samples.len())];
            let power = near.iter().map(|x| x * x).sum::<f32>() / near.len().max(1) as f32;
            10.0 * (power + 1e-12).log10()
        })
        .collect()
}
