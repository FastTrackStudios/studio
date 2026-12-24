//! The pitch being sung now, from the samples as they arrive.

/// The detector works at about this rate: a voice's period needs no more,
/// and the exact period is then found in the samples themselves.
const COARSE_RATE: f64 = 12_000.0;
/// Seconds between two looks.
const HOP: f64 = 0.0025;
/// The highest voice looked for, in Hz.
const HIGHEST: f64 = 1_200.0;
/// How alike two periods must be for a voice to start, and to go on.
const STARTS: f32 = 0.85;
const GOES_ON: f32 = 0.6;
/// The first peak this close to the highest is the period: a later one is
/// two periods, or three.
const NEAR_HIGHEST: f32 = 0.9;
/// And one this close is taken when it's the period of a moment ago.
const NEAR_LAST: f32 = 0.8;
/// Quieter than this there's no voice (-60 dB).
const SILENCE: f32 = 1e-6;

/// What was heard at one look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Samples from one period to the next.
    pub period: f64,
    /// How alike they are: 1 is the same.
    pub alike: f32,
}

/// Finds the period of one voice. It allocates when it's made, and never
/// after.
pub struct Detector {
    /// The newest samples, twice over so any stretch of them is one slice.
    fine: Ring,
    coarse: Ring,
    /// The low-pass before every `step`th sample is kept.
    smooth: Vec<f32>,
    step: usize,
    hop: usize,
    until_step: usize,
    until_look: usize,
    coarse_rate: f64,
    /// The longest period there's room for, the longest and the shortest
    /// looked for, in coarse samples.
    room: usize,
    longest: usize,
    shortest: usize,
    /// How alike the voice is with itself, by period.
    likeness: Vec<f32>,
    last: Option<Look>,
}

impl Detector {
    /// For voices down to `lowest` Hz: the lowest it can be set to.
    pub fn new(rate: f64, lowest: f64) -> Detector {
        let step = (rate / COARSE_RATE).round().max(1.0) as usize;
        let coarse_rate = rate / step as f64;
        let longest = (coarse_rate / lowest).ceil() as usize + 1;
        Detector {
            fine: Ring::new((longest + 2) * step * 3),
            coarse: Ring::new(longest * 2 + 4),
            smooth: low_pass(step),
            step,
            hop: (rate * HOP).round() as usize,
            until_step: 0,
            until_look: 0,
            coarse_rate,
            room: longest,
            longest,
            shortest: (coarse_rate / HIGHEST).floor().max(2.0) as usize,
            likeness: vec![0.0; longest + 2],
            last: None,
        }
    }

    /// Look for voices down to `lowest` Hz from now on: the higher, the
    /// sooner a change is heard.
    pub fn set_lowest(&mut self, lowest: f64) {
        self.longest = ((self.coarse_rate / lowest).ceil() as usize + 1).min(self.room);
    }

    pub fn reset(&mut self) {
        self.fine.clear();
        self.coarse.clear();
        (self.until_step, self.until_look, self.last) = (0, 0, None);
    }

    /// Take the next sample. Answers when it's time for a look: `None` in it
    /// is that nobody sings.
    pub fn push(&mut self, sample: f32) -> Option<Option<Look>> {
        self.fine.push(sample);
        if self.until_step == 0 {
            self.until_step = self.step;
            let newest = self.fine.newest(self.smooth.len());
            self.coarse.push(dot(newest, &self.smooth));
        }
        self.until_step -= 1;
        if self.until_look == 0 {
            self.until_look = self.hop;
            self.last = self.look();
            self.until_look -= 1;
            return Some(self.last);
        }
        self.until_look -= 1;
        None
    }

    fn look(&mut self) -> Option<Look> {
        let window = self.longest;
        let samples = self.coarse.newest(window * 2 + 2);
        let end = samples.len();
        let now = &samples[end - window..];
        let own: f32 = dot(now, now);
        if own / (window as f32) < SILENCE {
            return None;
        }
        // Likeness with itself `lag` ago: 1 for a sound that repeats.
        let first = self.shortest - 1;
        let mut then: f32 = {
            let ago = &samples[end - window - first..end - first];
            dot(ago, ago)
        };
        for lag in first..=self.longest + 1 {
            let ago = &samples[end - window - lag..end - lag];
            self.likeness[lag] = 2.0 * dot(now, ago) / (own + then).max(f32::MIN_POSITIVE);
            if lag <= self.longest {
                let (enters, leaves) = (samples[end - window - lag - 1], samples[end - lag - 1]);
                then = (then + enters * enters - leaves * leaves).max(0.0);
            }
        }
        let peaks = || {
            (self.shortest..=self.longest).filter(|&lag| {
                let at = self.likeness[lag];
                at > 0.3 && at >= self.likeness[lag - 1] && at > self.likeness[lag + 1]
            })
        };
        let highest = peaks().map(|lag| self.likeness[lag]).fold(0.0, f32::max);
        if highest < if self.last.is_some() { GOES_ON } else { STARTS } {
            return None;
        }
        let kept = self.last.and_then(|last| {
            let expected = last.period / self.step as f64;
            peaks().find(|&lag| (lag as f64 / expected).ln().abs() < 0.12 && self.likeness[lag] > highest * NEAR_LAST)
        });
        let lag = kept.or_else(|| peaks().find(|&lag| self.likeness[lag] > highest * NEAR_HIGHEST))?;
        let (aside, alike) = summit(self.likeness[lag - 1], self.likeness[lag], self.likeness[lag + 1]);
        let look = self.exactly((lag as f64 + aside) * self.step as f64);
        Some(Look {
            alike: look.alike.max(alike),
            ..look
        })
    }

    /// The period to a small part of a sample, from about what it is.
    fn exactly(&self, about: f64) -> Look {
        let window = (about * 2.0).max(self.longest as f64 * self.step as f64 * 0.5) as usize;
        let reach = self.step.max(2);
        let middle = about.round() as usize;
        let samples = self.fine.newest(window + middle + reach + 2);
        let end = samples.len();
        let now = &samples[end - window..];
        let own = dot(now, now);
        let like = |lag: usize| {
            let ago = &samples[end - window - lag..end - lag];
            2.0 * dot(now, ago) / (own + dot(ago, ago)).max(f32::MIN_POSITIVE)
        };
        let mut best = (middle, f32::MIN);
        for lag in middle.saturating_sub(reach).max(2)..=middle + reach {
            let alike = like(lag);
            if alike > best.1 {
                best = (lag, alike);
            }
        }
        let (aside, alike) = summit(like(best.0 - 1), best.1, like(best.0 + 1));
        Look {
            period: best.0 as f64 + aside,
            alike,
        }
    }
}

/// Where the top of a curve through three points is from the middle one, and
/// how high.
pub(crate) fn summit(a: f32, b: f32, c: f32) -> (f64, f32) {
    let bend = a - 2.0 * b + c;
    if bend >= 0.0 {
        return (0.0, b);
    }
    let aside = (0.5 * (a - c) / bend).clamp(-0.5, 0.5);
    (f64::from(aside), b - 0.25 * (a - c) * aside)
}

pub(crate) fn dot(a: &[f32], b: &[f32]) -> f32 {
    let (a8, b8) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f32 = a8.remainder().iter().zip(b8.remainder()).map(|(x, y)| x * y).sum();
    let mut sums = [0.0f32; 8];
    for (x, y) in a8.zip(b8) {
        for n in 0..8 {
            sums[n] += x[n] * y[n];
        }
    }
    rest + sums.iter().sum::<f32>()
}

/// A windowed sinc that keeps what every `step`th sample can carry.
fn low_pass(step: usize) -> Vec<f32> {
    let length = step * 8 + 1;
    let half = (length / 2) as f64;
    let cut = 0.4 / step as f64;
    let raw: Vec<f64> = (0..length)
        .map(|n| {
            let x = n as f64 - half;
            let sinc = if x == 0.0 {
                2.0 * cut
            } else {
                (2.0 * std::f64::consts::PI * cut * x).sin() / (std::f64::consts::PI * x)
            };
            sinc * (0.5 + 0.5 * (std::f64::consts::PI * x / (half + 1.0)).cos())
        })
        .collect();
    let sum: f64 = raw.iter().sum();
    raw.iter().map(|weight| (weight / sum) as f32).collect()
}

/// The newest samples of a stream, always readable as one slice.
struct Ring {
    samples: Vec<f32>,
    length: usize,
    at: usize,
}

impl Ring {
    fn new(length: usize) -> Ring {
        Ring {
            samples: vec![0.0; length * 2],
            length,
            at: 0,
        }
    }

    fn clear(&mut self) {
        self.samples.fill(0.0);
        self.at = 0;
    }

    fn push(&mut self, sample: f32) {
        self.samples[self.at] = sample;
        self.samples[self.at + self.length] = sample;
        self.at = (self.at + 1) % self.length;
    }

    fn newest(&self, count: usize) -> &[f32] {
        let end = self.at + self.length;
        &self.samples[end - count.min(self.length)..end]
    }
}
