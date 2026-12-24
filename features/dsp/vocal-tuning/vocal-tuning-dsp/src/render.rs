//! Playing a plan: reads the recording, adds, and nothing else.

use crate::plan::{Copy, Grain, Plan};
use crate::sinc::{TAPS, between};

/// Samples a read between samples looks at before and after its place.
const BEFORE: i64 = TAPS as i64 / 2 - 1;

impl Plan {
    /// What of the recording is read to play samples `from..to`: the first
    /// sample and one past the last (they may lie outside the recording).
    pub fn reads(&self, from: i64, to: i64) -> (i64, i64) {
        let (mut low, mut high) = (i64::MAX, i64::MIN);
        for copy in self.copies_in(from, to) {
            low = low.min(from.max(copy.from as i64) - copy.shift);
            high = high.max(to.min(copy.to as i64 + 1) - copy.shift);
        }
        for grain in self.grains_in(from, to) {
            let (first, last) = ((from as f64).max(grain.at - grain.before), (to as f64).min(grain.at + grain.after));
            low = low.min((grain.source + (first - grain.at) * grain.speed) as i64 - BEFORE - 1);
            high = high.max((grain.source + (last - grain.at) * grain.speed) as i64 + TAPS as i64 - BEFORE + 1);
        }
        if low > high { (from, from) } else { (low, high) }
    }

    /// Play samples `from..from + out.len()` of one channel into `out`,
    /// over what was there. `recording` is that channel's samples from
    /// `starts` on (all of it from 0, or at least what [`reads`](Self::reads)
    /// says); outside it is silence.
    ///
    /// Real-time safe: no allocation, no waiting, and the same samples
    /// however the take is cut into calls.
    pub fn render(&self, from: i64, out: &mut [f32], recording: &[f32], starts: i64) {
        out.fill(0.0);
        let to = from + out.len() as i64;
        for copy in self.copies_in(from, to) {
            copy.add(from, out, recording, starts);
        }
        for grain in self.grains_in(from, to) {
            self.add(grain, from, out, recording, starts);
        }
        if !self.gains.is_empty() {
            for (n, x) in out.iter_mut().enumerate() {
                *x *= self.level((from + n as i64) as f64);
            }
        }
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

    fn add(&self, grain: &Grain, from: i64, out: &mut [f32], recording: &[f32], starts: i64) {
        let Some((first, last)) = inside(grain.at - grain.before, grain.at + grain.after, from, out.len()) else { return };
        let start = (from + first as i64) as f64;
        // Its place in the recording comes from the sample heard alone, so a
        // block that starts elsewhere rounds it the same.
        let place = |heard: f64| grain.source + (heard - grain.at) * grain.speed;
        // At its own speed every sample is read the same way past one, so
        // the weights are worked out once.
        let steady = (grain.speed == 1.0).then(|| (split(place(grain.at.ceil())), (from + first as i64) - grain.at.ceil() as i64)).map(|((whole, aside), n)| (whole + n - starts, aside));
        let still = steady.map(|(_, aside)| between(self.table, aside));
        for (n, x) in out[first..last].iter_mut().enumerate() {
            let away = start + n as f64 - grain.at;
            let rise = if away < 0.0 { away / grain.before } else { away / grain.after };
            let half = (rise * std::f64::consts::FRAC_PI_2).cos() as f32;
            let value = match (steady, &still) {
                (Some((whole, aside)), _) if aside == 0.0 => sample(recording, whole + n as i64),
                (Some((whole, _)), Some(weights)) => read(recording, whole + n as i64, weights),
                _ => {
                    let (below, aside) = split(place(start + n as f64));
                    read(recording, below - starts, &between(self.table, aside))
                }
            };
            *x += value * half * half;
        }
    }
}

impl Copy {
    fn add(&self, from: i64, out: &mut [f32], recording: &[f32], starts: i64) {
        let Some((first, last)) = inside(self.from, self.to, from, out.len()) else { return };
        for (n, x) in out[first..last].iter_mut().enumerate() {
            let heard = from + (first + n) as i64;
            let at = heard as f64;
            let mut value = sample(recording, heard - self.shift - starts);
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
        None => weights.iter().enumerate().map(|(tap, weight)| sample(recording, first + tap as i64) * weight).sum(),
    }
}
