//! A mark on every period of the voice.
//!
//! The tracker says roughly how long a period is. From the loudest peak of
//! each voiced stretch the marks are walked out both ways: the next one is
//! where the waveform looks most like it does around this one, which finds
//! the period to a fraction of a sample. The walk leans slightly towards the
//! waveform's own peaks, so a grain stays centred on the voice's pulse and
//! doesn't wander off over a long note.

use pitch_detection_dsp::swift_f0::{F0Frame, FRAME_SECONDS, VOICED};

use crate::listen::{Mark, Run};

/// How far from the tracker's period the walk looks, as a part of it.
const REACH: f64 = 0.12;
/// Past where the tracker heard a voice, the walk goes on while periods are
/// this alike, for so many seconds.
const STILL_VOICED: f32 = 0.85;
const PAST_THE_EDGE: f64 = 0.03;
/// Less alike than this, the tracker's period is taken over the waveform's.
const ALIKE: f32 = 0.4;
/// How much of the way to the waveform's peak a mark leans, and the most, as
/// a part of a period.
const LEAN: f64 = 0.1;
const MOST_LEAN: f64 = 0.01;
/// Frames the tracker may lose in the middle of a voiced stretch.
const BRIDGE: usize = 1;
/// The fewest marks that are worth calling a run.
const FEWEST: usize = 4;

/// Every voiced stretch of `samples`, marked.
pub(crate) fn runs(samples: &[f32], rate: f64, frames: &[F0Frame]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for (first, last) in voiced(frames) {
        let walk = Walk {
            samples,
            rate,
            frames,
            first,
            last,
        };
        let after = runs.last().map_or(0.0, |run: &Run| run.span().1);
        let marks: Vec<Mark> = walk
            .marks()
            .into_iter()
            .filter(|mark| mark.at > after + 0.5 * mark.period)
            .collect();
        if marks.len() >= FEWEST {
            runs.push(Run { marks });
        }
    }
    runs
}

/// The voiced stretches as first and last frame, a lost frame bridged, cut
/// where the pitch leaps further than a voice does without a break.
fn voiced(frames: &[F0Frame]) -> Vec<(usize, usize)> {
    let mut stretches: Vec<(usize, usize)> = Vec::new();
    for (n, frame) in frames.iter().enumerate().filter(|(_, frame)| frame.confidence >= VOICED) {
        match stretches.last_mut() {
            Some((_, last)) if n - *last <= 1 + BRIDGE && (frame.hz / frames[*last].hz).log2().abs() < 0.8 => *last = n,
            _ => stretches.push((n, n)),
        }
    }
    stretches
}

struct Walk<'a> {
    samples: &'a [f32],
    rate: f64,
    frames: &'a [F0Frame],
    first: usize,
    last: usize,
}

impl Walk<'_> {
    fn marks(&self) -> Vec<Mark> {
        let Some(start) = self.start() else { return Vec::new() };
        let (from, to) = (self.time(self.first), self.time(self.last));
        let mut marks = Vec::new();
        self.walk(start, -1.0, from, &mut marks);
        marks.reverse();
        self.walk(start, 1.0, to, &mut marks);
        marks
    }

    fn time(&self, frame: usize) -> f64 {
        frame as f64 * FRAME_SECONDS * self.rate
    }

    /// The tracker's period at sample `at`, between its frames.
    fn expected(&self, at: f64) -> f64 {
        let frame = (at / self.rate / FRAME_SECONDS).clamp(self.first as f64, self.last as f64);
        let below = frame as usize;
        let hz = |n: usize| {
            let n = n.clamp(self.first, self.last);
            // A bridged frame's pitch is a guess: take the one before it.
            let sure = (self.first..=n)
                .rev()
                .find(|n| self.frames[*n].confidence >= VOICED)
                .unwrap_or(self.first);
            f64::from(self.frames[sure].hz)
        };
        let (a, b) = (hz(below), hz(below + 1));
        self.rate / (a * (b / a).powf(frame - below as f64))
    }

    /// The highest peak near the stretch's loudest frame, on the side the
    /// voice peaks to.
    fn start(&self) -> Option<f64> {
        let hop = FRAME_SECONDS * self.rate;
        let loudest = (self.first..=self.last).max_by(|a, b| self.power(*a, hop).total_cmp(&self.power(*b, hop)))?;
        let centre = self.time(loudest);
        let half = self.expected(centre) * 0.5;
        self.peak(centre, half)
    }

    fn power(&self, frame: usize, hop: f64) -> f32 {
        let centre = self.time(frame);
        self.slice(centre - hop * 0.5, centre + hop * 0.5).iter().map(|x| x * x).sum()
    }

    fn slice(&self, from: f64, to: f64) -> &[f32] {
        let end = self.samples.len();
        let from = (from.max(0.0) as usize).min(end);
        &self.samples[from..(to.max(0.0) as usize).clamp(from, end)]
    }

    /// The waveform's highest sample within `reach` of `centre`.
    fn peak(&self, centre: f64, reach: f64) -> Option<f64> {
        let from = (centre - reach).max(0.0) as usize;
        let near = self.slice(centre - reach, centre + reach);
        let (at, _) = near.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
        Some((from + at) as f64)
    }

    /// Marks from `start` on (`way` 1) or back (−1), as far as `edge` and a
    /// little past it while the voice goes on. The start itself goes with
    /// the walk forward.
    fn walk(&self, start: f64, way: f64, edge: f64, marks: &mut Vec<Mark>) {
        let past = PAST_THE_EDGE * self.rate;
        let end = self.samples.len() as f64;
        let mut at = start;
        loop {
            let expected = self.expected(at);
            let found = self.next(at, way, expected);
            let (step, clarity) = match found {
                Some((step, clarity)) if clarity >= ALIKE => (step, clarity),
                Some((_, clarity)) => (expected, clarity),
                None => (expected, 0.0),
            };
            if way > 0.0 {
                marks.push(Mark { at, period: step, clarity });
            }
            let mut next = at + way * step;
            if let Some(peak) = self.peak(next, step * 0.25) {
                next += ((peak - next) * LEAN).clamp(-MOST_LEAN * step, MOST_LEAN * step);
            }
            let over = way * (next - edge);
            if over > past || (over > 0.0 && clarity < STILL_VOICED) || next < step || next + step >= end {
                return;
            }
            if way < 0.0 {
                marks.push(Mark {
                    at: next,
                    period: step,
                    clarity,
                });
            }
            at = next;
        }
    }

    /// How far the waveform around `at` is from where it repeats, near
    /// `expected` samples away, and how alike the two are.
    fn next(&self, at: f64, way: f64, expected: f64) -> Option<(f64, f32)> {
        let centre = at.round() as i64;
        let half = (expected * 0.5).ceil() as i64;
        let (near, far) = ((expected * (1.0 - REACH)) as i64, (expected * (1.0 + REACH)).ceil() as i64);
        let window = |centre: i64| {
            let from = usize::try_from(centre - half).ok()?;
            self.samples.get(from..from + 2 * half as usize + 1)
        };
        let here = window(centre)?;
        let own: f32 = here.iter().map(|x| x * x).sum();
        let alike = |lag: i64| -> Option<f32> {
            let there = window(centre + if way > 0.0 { lag } else { -lag })?;
            let (mut cross, mut power) = (0.0f32, 0.0f32);
            for (a, b) in here.iter().zip(there) {
                cross += a * b;
                power += b * b;
            }
            Some(cross / (own * power).sqrt().max(1e-12))
        };
        let scores: Vec<f32> = (near - 1..=far + 1).map(|lag| alike(lag).unwrap_or(-1.0)).collect();
        let best = (1..scores.len() - 1).max_by(|a, b| scores[*a].total_cmp(&scores[*b]))?;
        let (before, peak, after) = (scores[best - 1], scores[best], scores[best + 1]);
        let bend = before - 2.0 * peak + after;
        let aside = if bend < 0.0 {
            f64::from(0.5 * (before - after) / bend).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        Some(((near - 1 + best as i64) as f64 + aside, peak))
    }
}
