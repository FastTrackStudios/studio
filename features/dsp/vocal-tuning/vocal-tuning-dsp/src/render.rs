//! Playing a plan: reads the recording, adds, and nothing else.

use crate::plan::{Copy, Grain, Plan};
use crate::sinc::{TAPS, between};

/// Samples a read between samples looks at before and after its place.
const BEFORE: i64 = TAPS as i64 / 2 - 1;
/// How far on from a sample [`Plan::first_read`] looks for notes, and the
/// furthest one may be moved to count, in samples: half of what a player
/// that locates has read at once, so the other half plays while the rest
/// comes. One moved further is read when it's reached.
const SOON: i64 = 6_000;

/// The furthest one way a piece reads.
struct Read {
    /// The sample heard, and the recording's read for it.
    heard: i64,
    from: i64,
}

impl Plan {
    /// The first sample of the recording read to play on from sample `at`:
    /// `at` itself, or a note heard within [`SOON`] of it that was sung
    /// before it.
    pub fn first_read(&self, at: i64) -> i64 {
        let now = self.pieces_read(at, at + 1).map(|(first, _)| first.from).min().unwrap_or(at);
        self.pieces_read(at, at + SOON)
            .filter(|(first, _)| first.heard - first.from <= SOON)
            .fold(now, |now, (first, _)| now.min(first.from))
    }

    /// The last sample of the recording read to play backwards from sample
    /// `at`, as [`Plan::first_read`] is the first.
    pub fn last_read(&self, at: i64) -> i64 {
        let now = self.pieces_read(at, at + 1).map(|(_, last)| last.from).max().unwrap_or(at);
        self.pieces_read(at - SOON, at + 1)
            .filter(|(_, last)| last.from - last.heard <= SOON)
            .fold(now, |now, (_, last)| now.max(last.from))
    }

    /// The first and the last sample of `from..to` heard of every piece in
    /// it, and what's read for them.
    fn pieces_read(&self, from: i64, to: i64) -> impl Iterator<Item = (Read, Read)> {
        let heard = move |starts: f64, ends: f64| {
            let first = (starts.ceil() as i64).clamp(from, to - 1);
            (first, (ends.ceil() as i64 - 1).clamp(first, to - 1))
        };
        let reads = |(first, last): (i64, i64), from: (i64, i64)| {
            (
                Read {
                    heard: first,
                    from: from.0,
                },
                Read { heard: last, from: from.1 },
            )
        };
        let copies = self.copies_in(from, to).map(move |copy| {
            let (first, last) = heard(copy.from, copy.to);
            reads((first, last), (first - copy.shift, last - copy.shift))
        });
        let grains = self.grains_in(from, to).map(move |grain| {
            let (first, last) = heard(grain.at - grain.before, grain.at + grain.after);
            let (starts, ends) = grain.reads(first, (last - first) as usize + 1);
            reads((first, last), (starts, ends - 1))
        });
        copies.chain(grains)
    }

    /// Play samples `from..from + out.len()` of one channel into `out`,
    /// over what was there. `recording` fills a slice with that channel's
    /// samples from one on (silence outside it); it's asked for a piece at a
    /// time, each no longer than `scratch` or than twice `out` and a few.
    ///
    /// Real-time safe if `recording` is: no allocation, no waiting, and the
    /// same samples however the take is cut into calls.
    pub fn render(&self, from: i64, out: &mut [f32], scratch: &mut [f32], mut recording: impl FnMut(i64, &mut [f32])) {
        out.fill(0.0);
        let to = from + out.len() as i64;
        for copy in self.copies_in(from, to) {
            let Some((first, last)) = inside(copy.from, copy.to, from, out.len()) else {
                continue;
            };
            for (part, heard) in out[first..last]
                .chunks_mut(scratch.len())
                .zip((from + first as i64..).step_by(scratch.len()))
            {
                let samples = &mut scratch[..part.len()];
                recording(heard - copy.shift, samples);
                copy.add(heard, part, samples);
            }
        }
        for grain in self.grains_in(from, to) {
            let Some((first, last)) = inside(grain.at - grain.before, grain.at + grain.after, from, out.len()) else {
                continue;
            };
            let heard = from + first as i64;
            let (starts, ends) = grain.reads(heard, last - first);
            // A grain is a few periods: more than the scratch holds is no
            // voice's.
            let Some(samples) = scratch.get_mut(..(ends - starts) as usize) else {
                continue;
            };
            recording(starts, samples);
            self.add(grain, heard, &mut out[first..last], samples, starts);
        }
        if !self.gains.is_empty() {
            for (n, x) in out.iter_mut().enumerate() {
                *x *= self.level((from + n as i64) as f64);
            }
        }
    }

    /// The whole take, one channel of it, into a buffer of its own.
    pub fn render_whole(&self, recording: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; self.frames()];
        self.render(0, &mut out, &mut vec![0.0; 1 << 15], |from, into| read_from(recording, from, into));
        out
    }

    fn copies_in(&self, from: i64, to: i64) -> impl Iterator<Item = &Copy> {
        // In order of both their starts and their ends.
        let first = self.copies.partition_point(|copy| copy.to <= from as f64);
        self.copies[first..].iter().take_while(move |copy| copy.from < to as f64)
    }

    fn grains_in(&self, from: i64, to: i64) -> impl Iterator<Item = &Grain> {
        let first = self.grains.partition_point(|grain| grain.at + self.reach <= from as f64);
        let until = to as f64 + self.reach;
        self.grains[first..].iter().take_while(move |grain| grain.at < until)
    }

    fn level(&self, at: f64) -> f32 {
        let place = (at / self.gain_step).max(0.0);
        let below = (place as usize).min(self.gains.len() - 1);
        let (a, b) = (self.gains[below], self.gains[(below + 1).min(self.gains.len() - 1)]);
        a + (b - a) * (place - below as f64) as f32
    }

    /// `out` is heard from `heard` on; `samples` are the recording's from
    /// `starts`.
    fn add(&self, grain: &Grain, heard: i64, out: &mut [f32], samples: &[f32], starts: i64) {
        // At its own speed every sample is read the same way past one, so
        // the weights are worked out once.
        let steady = (grain.speed == 1.0).then(|| {
            let mark = grain.at.ceil();
            let (whole, aside) = split(grain.place(mark));
            (whole + heard - mark as i64 - starts, aside)
        });
        let still = steady.map(|(_, aside)| between(self.table, aside));
        for (n, x) in out.iter_mut().enumerate() {
            let at = (heard + n as i64) as f64;
            let away = at - grain.at;
            let rise = if away < 0.0 { away / grain.before } else { away / grain.after };
            let half = (rise * std::f64::consts::FRAC_PI_2).cos() as f32;
            let value = match (steady, &still) {
                (Some((whole, 0.0)), _) => sample(samples, whole + n as i64),
                (Some((whole, _)), Some(weights)) => read(samples, whole + n as i64, weights),
                _ => {
                    let (below, aside) = split(grain.place(at));
                    read(samples, below - starts, &between(self.table, aside))
                }
            };
            *x += value * half * half;
        }
    }
}

impl vocal_tuning::TunedTake for Plan {
    fn first_read(&self, at: i64) -> i64 {
        Plan::first_read(self, at)
    }

    fn last_read(&self, at: i64) -> i64 {
        Plan::last_read(self, at)
    }

    fn render(&self, from: i64, out: &mut [f32], scratch: &mut [f32], recording: &mut dyn FnMut(i64, &mut [f32])) {
        Plan::render(self, from, out, scratch, recording);
    }
}

impl Grain {
    /// Where in the recording it reads what's heard at `at`. It comes from
    /// the sample heard alone, so a block that starts elsewhere rounds it
    /// the same.
    fn place(&self, at: f64) -> f64 {
        self.source + (at - self.at) * self.speed
    }

    /// The samples read for `count` heard from `heard`: the first, and one
    /// past the last.
    fn reads(&self, heard: i64, count: usize) -> (i64, i64) {
        let last = heard + count as i64 - 1;
        (
            self.place(heard as f64) as i64 - BEFORE - 2,
            self.place(last as f64) as i64 + TAPS as i64 - BEFORE + 2,
        )
    }
}

impl Copy {
    /// Add what's heard from `heard` on, `samples` being it.
    fn add(&self, heard: i64, out: &mut [f32], samples: &[f32]) {
        for (n, (x, sample)) in out.iter_mut().zip(samples).enumerate() {
            let at = (heard + n as i64) as f64;
            let mut value = *sample;
            for (away, fade) in [(at - self.from, self.fade.0), (self.to - at, self.fade.1)] {
                if away < fade {
                    let part = (away / fade * std::f64::consts::FRAC_PI_2).sin() as f32;
                    value *= part * part;
                }
            }
            *x += value;
        }
    }
}

/// `recording`'s samples from `from` on into `into`, silence outside it.
pub fn read_from(recording: &[f32], from: i64, into: &mut [f32]) {
    into.fill(0.0);
    let (skip, first) = ((-from).max(0) as usize, from.max(0) as usize);
    if let (Some(into), Some(samples)) = (into.get_mut(skip..), recording.get(first..)) {
        into.iter_mut().zip(samples).for_each(|(into, sample)| *into = *sample);
    }
}

/// The sample at or before a place, and how far past it that is.
fn split(place: f64) -> (i64, f64) {
    let below = place.floor();
    (below as i64, place - below)
}

/// The part of `out` (heard from `from`) between two places heard.
fn inside(start: f64, end: f64, from: i64, length: usize) -> Option<(usize, usize)> {
    let first = (start.ceil() as i64 - from).max(0) as usize;
    let last = usize::try_from(end.ceil() as i64 - from).ok()?.min(length);
    (first < last).then_some((first, last))
}

#[inline]
fn sample(recording: &[f32], at: i64) -> f32 {
    usize::try_from(at).ok().and_then(|at| recording.get(at)).copied().unwrap_or(0.0)
}

/// The recording a little past sample `below`, by `weights`.
#[inline]
fn read(recording: &[f32], below: i64, weights: &[f32; TAPS]) -> f32 {
    let first = below - BEFORE;
    match usize::try_from(first).ok().and_then(|first| recording.get(first..first + TAPS)) {
        Some(near) => near.iter().zip(weights).map(|(x, weight)| x * weight).sum(),
        // At the edges of what there is.
        None => weights
            .iter()
            .enumerate()
            .map(|(tap, weight)| sample(recording, first + tap as i64) * weight)
            .sum(),
    }
}
