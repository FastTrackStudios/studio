//! The sound at another device's rate, for one that has no other: a windowed
//! sinc, of [`TAPS`] frames at each fraction of a frame there is between the
//! two rates. What it costs is told ([`crate::Speaker`] says it converts); a
//! device that can play home's own rate has none of this.

use std::f64::consts::PI;

/// Frames of the slower rate each frame is made from.
const TAPS: usize = 128;
/// Kaiser's window, about 90 dB.
const BETA: f64 = 9.0;
/// The top of what passes, of the slower rate's half: past 20 kHz at 44.1.
const PASSES: f64 = 0.955;
/// Frames made at a time.
const AT_ONCE: usize = 256;

pub(crate) struct Convert {
    /// Between two of home's frames there are `up` places, and one frame here
    /// is `down` of them.
    up: usize,
    down: usize,
    taps: usize,
    /// `taps` weights for each of the `up` places.
    weights: Vec<f32>,
    /// Home's frames, interleaved: the last `taps`, and room for the next.
    kept: Vec<f32>,
    at: usize,
}

impl Convert {
    /// From `there` to `here`, frames a second; none when they're the same.
    pub(crate) fn between(there: u32, here: u32) -> Option<Convert> {
        if there == here || there == 0 || here == 0 {
            return None;
        }
        let shared = common(there, here);
        let (up, down) = ((here / shared) as usize, (there / shared) as usize);
        let slower = (f64::from(here) / f64::from(there)).min(1.0);
        let taps = (TAPS as f64 / slower).ceil() as usize;
        let passes = slower * PASSES;
        let middle = (taps / 2 - 1) as f64;
        let mut weights = Vec::with_capacity(up * taps);
        for place in 0..up {
            let past = place as f64 / up as f64;
            let these: Vec<f64> = (0..taps)
                .map(|n| {
                    let away = n as f64 - middle - past;
                    let edge = away / (taps as f64 / 2.0);
                    let window = bessel(BETA * (1.0 - edge * edge).max(0.0).sqrt()) / bessel(BETA);
                    sinc(away * passes) * passes * window
                })
                .collect();
            let whole: f64 = these.iter().sum();
            weights.extend(these.iter().map(|weight| (weight / whole) as f32));
        }
        Some(Convert {
            up,
            down,
            taps,
            weights,
            kept: vec![0.0; (taps + AT_ONCE * down / up + 1) * 2],
            at: 0,
        })
    }

    /// How many of home's frames the last one made is behind the last one
    /// that went in, to the nearest.
    pub(crate) fn behind(&self) -> usize {
        let past = self.at as f64 / self.up as f64;
        ((self.taps / 2) as f64 + self.ratio() - past).round() as usize
    }

    /// Home's frames for each one here.
    pub(crate) fn ratio(&self) -> f64 {
        self.down as f64 / self.up as f64
    }

    /// `out` filled, `more` asked for home's next frames. Real-time safe.
    pub(crate) fn fill(&mut self, out: &mut [f32], mut more: impl FnMut(&mut [f32])) {
        for out in out.chunks_mut(AT_ONCE * 2) {
            let frames = out.len() / 2;
            let end = self.at + frames * self.down;
            let next = end / self.up;
            more(&mut self.kept[self.taps * 2..(self.taps + next) * 2]);
            for (n, frame) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let at = self.at + n * self.down;
                let weights = &self.weights[at % self.up * self.taps..][..self.taps];
                let from = &self.kept[at / self.up * 2..][..self.taps * 2];
                *frame = weights
                    .iter()
                    .zip(from.as_chunks::<2>().0)
                    .fold([0.0; 2], |[left, right], (weight, [l, r])| [left + weight * l, right + weight * r]);
            }
            self.kept.copy_within(next * 2..(self.taps + next) * 2, 0);
            self.at = end % self.up;
        }
    }
}

fn common(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { common(b, a % b) }
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 { 1.0 } else { (PI * x).sin() / (PI * x) }
}

/// The modified Bessel function of order zero.
fn bessel(x: f64) -> f64 {
    let mut term = 1.0;
    (1..40).fold(1.0, |sum, n| {
        term *= (x / 2.0 / f64::from(n)).powi(2);
        sum + term
    })
}
