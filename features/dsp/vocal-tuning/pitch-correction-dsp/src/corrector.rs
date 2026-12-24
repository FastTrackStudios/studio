//! The live corrector: samples in, the same voice on the note out, a fixed
//! few milliseconds later.
//!
//! The voice is played a period at a time. Each period heard is one that was
//! sung, taken from the nearest place that's in step with the one before it,
//! and set down a corrected period after it. Where nobody sings, or before
//! the pitch is known, the input is played as it is, and the two meet where
//! their waveforms agree.

use crate::detector::{Detector, dot, summit};
use crate::retune::{Aim, Bent, Retune};
use vocal_tuning_dsp::sinc::{TAPS, between, table};

/// Samples a read between samples looks at after its place, and some to
/// spare for rounding.
const AHEAD: i64 = TAPS as i64 / 2 + 2;
/// How far from where the next period should be it's looked for, as a part
/// of one.
const LOOK: f64 = 0.12;
/// How much of the way to the voice's peak a period's middle leans, and the
/// most, as a part of a period. Cut anywhere else, its ring is cut short.
const LEAN: f64 = 0.1;
const MOST_LEAN: f64 = 0.01;
/// The most a period is moved, in semitones.
const MOST: f64 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub aim: Aim,
    /// Semitones the voice's colour is moved.
    pub formant: f64,
    /// The lowest the singer goes, in Hz.
    pub lowest: f64,
    /// Out in under a millisecond, the correction following the voice by a
    /// period or two; without, the two are together.
    pub low_latency: bool,
}

/// The lowest [`Settings::lowest`], in Hz.
pub const LOWEST: f64 = 40.0;

impl Settings {
    /// How long until what goes in comes out, in samples.
    pub fn latency(&self, rate: f64) -> u32 {
        let least = AHEAD as u32 + 8;
        if self.low_latency {
            least
        } else {
            (rate / self.lowest.max(LOWEST)).ceil() as u32 + least
        }
    }
}

/// One period of the voice, or the input as it is.
#[derive(Clone, Copy, Debug)]
struct Grain {
    /// Where it's heard, and where it's read from.
    at: f64,
    source: f64,
    before: f64,
    /// Not known until the one after it is laid.
    after: f64,
    speed: f64,
}

impl Grain {
    fn level(&self, t: f64) -> f32 {
        let away = t - self.at;
        let part = if away < 0.0 { -away / self.before } else { away / self.after };
        if part >= 1.0 {
            return 0.0;
        }
        let half = (part * std::f64::consts::FRAC_PI_2).cos() as f32;
        half * half
    }
}

#[derive(Clone, Copy, Debug)]
enum Playing {
    /// The input as it is.
    Input,
    /// Periods: the one heard now and the one coming in.
    Voice(Grain, Grain),
    /// The last period, and the input coming in from `from` over `fade`.
    Leaving { grain: Grain, from: f64, fade: f64 },
    /// The input going out, and the first period.
    Entering { grain: Grain, from: f64, fade: f64 },
}

/// One voice in up to two channels.
pub struct Corrector {
    settings: Settings,
    latency: i64,
    rate: f64,
    detector: Detector,
    retune: Retune,
    since_look: usize,
    period: Option<f64>,
    bent: Option<Bent>,
    /// The channels' newest samples, and both together for finding periods.
    input: [History; 2],
    mono: History,
    /// Samples taken.
    now: i64,
    playing: Playing,
}

impl Corrector {
    /// It allocates here, and never after: every setting has room.
    pub fn new(rate: f64, settings: Settings) -> Corrector {
        let kept = (rate / LOWEST * 7.0) as usize + 64;
        let mut detector = Detector::new(rate, LOWEST);
        detector.set_lowest(settings.lowest);
        // Worked out now, not on the audio thread.
        table();
        Corrector {
            settings,
            latency: i64::from(settings.latency(rate)),
            rate,
            detector,
            retune: Retune::default(),
            since_look: 0,
            period: None,
            bent: None,
            input: [History::new(kept), History::new(kept)],
            mono: History::new(kept),
            now: 0,
            playing: Playing::Input,
        }
    }

    pub fn set(&mut self, settings: Settings) {
        let latency = i64::from(settings.latency(self.rate));
        if settings.lowest != self.settings.lowest {
            self.detector.set_lowest(settings.lowest);
        }
        if latency != self.latency {
            // What's heard jumps to another moment: begin again from there.
            self.latency = latency;
            self.playing = Playing::Input;
        }
        self.settings = settings;
    }

    pub fn settings(&self) -> Settings {
        self.settings
    }

    pub fn latency(&self) -> u32 {
        self.latency as u32
    }

    /// What's sung now and where it's brought; none when nobody sings.
    pub fn bent(&self) -> Option<Bent> {
        self.bent
    }

    pub fn reset(&mut self) {
        self.detector.reset();
        self.retune.rest();
        (self.since_look, self.period, self.bent, self.now, self.playing) = (0, None, None, 0, Playing::Input);
        self.input.iter_mut().chain([&mut self.mono]).for_each(History::clear);
    }

    /// Take a sample of each channel and give one of each. Real-time safe.
    pub fn process(&mut self, sample: [f32; 2]) -> [f32; 2] {
        let mono = 0.5 * (sample[0] + sample[1]);
        self.input[0].push(sample[0]);
        self.input[1].push(sample[1]);
        self.mono.push(mono);
        self.now += 1;
        self.since_look += 1;
        if let Some(look) = self.detector.push(mono) {
            let seconds = self.since_look as f64 / self.rate;
            self.since_look = 0;
            self.period = look.map(|look| look.period);
            self.bent = self
                .period
                .map(|period| self.retune.hear(self.rate / period, seconds, &self.settings.aim));
            if self.bent.is_none() {
                self.retune.rest();
            }
        }
        // The newest sample taken is `now - 1`.
        let t = self.now - 1 - self.latency;
        if t < 0 {
            return [0.0; 2];
        }
        self.lay(t as f64);
        [self.read(0, t), self.read(1, t)]
    }

    /// See that what's heard at `t` and after is laid out.
    fn lay(&mut self, t: f64) {
        match self.playing {
            Playing::Input => {
                if let Some(period) = self.period.filter(|period| self.on_peak(t, *period)) {
                    // The input itself is the first period.
                    let first = Grain {
                        at: t,
                        source: t,
                        before: period,
                        after: period,
                        speed: 1.0,
                    };
                    let (after, next) = self.next(&first, period);
                    self.playing = Playing::Entering {
                        grain: next,
                        from: t,
                        fade: after,
                    };
                }
            }
            Playing::Entering { grain, .. } if t >= grain.at => self.playing = self.follow(grain),
            Playing::Voice(_, grain) if t >= grain.at => self.playing = self.follow(grain),
            Playing::Leaving { from, fade, .. } if t >= from + fade => self.playing = Playing::Input,
            _ => {}
        }
    }

    /// What comes after `grain`, which is heard from now on.
    fn follow(&self, mut grain: Grain) -> Playing {
        match self.period {
            Some(period) => {
                let (after, next) = self.next(&grain, period);
                grain.after = after;
                Playing::Voice(grain, next)
            }
            None => {
                // The input again, from where it's in step with this period.
                let period = grain.before;
                let there = self.in_step(grain.source, period, grain.at + period, grain.at + period * 0.5);
                let fade = (there - grain.at).max(period * 0.5);
                grain.after = fade;
                Playing::Leaving {
                    grain,
                    from: grain.at,
                    fade,
                }
            }
        }
    }

    /// The period after `grain`, and how far it is from it.
    fn next(&self, grain: &Grain, period: f64) -> (f64, Grain) {
        let by = self.bent.map_or(0.0, |bent| bent.by).clamp(-MOST, MOST);
        let spacing = period / 2f64.powf(by / 12.0);
        let speed = 2f64.powf(self.settings.formant / 12.0);
        // Never wider than a period of the voice either side.
        let most = period / speed;
        let at = grain.at + spacing;
        // Everything it reads has to have come in by when it's heard.
        let ahead = (self.latency - AHEAD) as f64 - spacing.min(most) * (speed - 1.0).max(0.0);
        let latest = at + ahead.min(period * 0.5);
        let source = self.in_step(grain.source, period, at, latest);
        // Where it's heard leans as far as where it's read from, so the
        // voice stays in step with itself.
        let lean = self.lean(source, period).min(latest - source);
        let (at, spacing) = (at + lean / speed, spacing + lean / speed);
        (
            spacing.min(most),
            Grain {
                at,
                source: source + lean,
                before: spacing.min(most),
                after: most,
                speed,
            },
        )
    }

    /// How far a period read around `source` leans to the voice's peak.
    fn lean(&self, source: f64, period: f64) -> f64 {
        let reach = (period * 0.25).min((self.now - 1) as f64 - source);
        if reach <= 1.0 {
            return 0.0;
        }
        ((self.peak(source, reach) - source) * LEAN).clamp(-MOST_LEAN * period, MOST_LEAN * period)
    }

    /// Whether `t` is a whole number of periods from the voice's last peak.
    fn on_peak(&self, t: f64, period: f64) -> bool {
        let newest = (self.now - 1) as f64;
        let peak = self.peak(newest - period * 0.5, period * 0.5);
        let away = (t - peak) / period;
        (away - away.round()).abs() * period <= 0.5
    }

    /// The highest sample within `reach` of `centre`.
    fn peak(&self, centre: f64, reach: f64) -> f64 {
        let (from, to) = ((centre - reach) as i64, (centre + reach) as i64 + 1);
        let near = self.mono.slice(from, to.min(self.now), self.now);
        let highest = near.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(at, _)| at);
        (from + highest as i64) as f64
    }

    /// The place nearest `wanted`, and no later than `latest`, a whole
    /// number of periods from `source`.
    fn in_step(&self, source: f64, period: f64, wanted: f64, latest: f64) -> f64 {
        let mut periods = ((wanted - source) / period).round();
        while source + periods * period > latest {
            periods -= 1.0;
        }
        if periods == 0.0 {
            return source;
        }
        self.agree(source, source + periods * period, period).min(latest)
    }

    /// Where near `there` the waveform is most like it is at `source`.
    fn agree(&self, source: f64, there: f64, period: f64) -> f64 {
        let (from, to) = (source.round() as i64, there.round() as i64);
        let newest = self.now - 1;
        let reach = (period * LOOK).ceil() as i64;
        // As much of the period after them as has come in, and enough before.
        let length = (period * 1.25) as i64;
        let end = (length / 2).min(newest - from.max(to) - reach - 1);
        let here = self.mono.slice(from + end - length, from + end, self.now);
        let own = dot(here, here);
        let like = |aside: i64| {
            let other = self.mono.slice(to + aside + end - length, to + aside + end, self.now);
            2.0 * dot(here, other) / (own + dot(other, other)).max(f32::MIN_POSITIVE)
        };
        let stride = (reach / 8).max(1);
        let around = |middle: i64, reach: i64, stride: i64| {
            let mut best = (middle, f32::MIN);
            let mut aside = middle - reach;
            while aside <= middle + reach {
                let alike = like(aside);
                if alike > best.1 {
                    best = (aside, alike);
                }
                aside += stride;
            }
            best
        };
        let mut best = around(0, reach, stride);
        if stride > 1 {
            best = around(best.0, (stride - 1).min(reach - best.0.abs()).max(0), 1);
        }
        if best.1 < 0.3 {
            return there;
        }
        let (aside, _) = summit(like(best.0 - 1), best.1, like(best.0 + 1));
        // `source` was rounded: what it's off by, this is off by too.
        (to + best.0) as f64 + aside + (source - from as f64)
    }

    fn read(&self, channel: usize, t: i64) -> f32 {
        let input = &self.input[channel];
        let at = t as f64;
        let grain = |grain: &Grain| {
            let level = grain.level(at);
            if level == 0.0 {
                0.0
            } else {
                level * input.between(grain.source + (at - grain.at) * grain.speed, self.now)
            }
        };
        let rise = |from: f64, fade: f64| {
            let half = (((at - from) / fade).clamp(0.0, 1.0) * std::f64::consts::FRAC_PI_2).sin() as f32;
            half * half
        };
        match &self.playing {
            Playing::Input => input.at(t, self.now),
            Playing::Voice(a, b) => grain(a) + grain(b),
            Playing::Leaving { grain: last, from, fade } => grain(last) + rise(*from, *fade) * input.at(t, self.now),
            Playing::Entering { grain: first, from, fade } => grain(first) + (1.0 - rise(*from, *fade)) * input.at(t, self.now),
        }
    }
}

/// A channel's newest samples by when they came, any stretch as one slice.
struct History {
    samples: Vec<f32>,
    length: usize,
    at: usize,
}

impl History {
    fn new(length: usize) -> History {
        History {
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

    /// Samples `from..to`, `now` having come in. What's no longer kept, or
    /// hasn't come, is read as the nearest that is.
    fn slice(&self, from: i64, to: i64, now: i64) -> &[f32] {
        let end = (self.at + self.length) as i64;
        let count = (to - from).clamp(0, self.length as i64);
        let to = (end - (now - to)).clamp(end - self.length as i64 + count, end);
        &self.samples[(to - count) as usize..to as usize]
    }

    fn at(&self, t: i64, now: i64) -> f32 {
        self.slice(t, t + 1, now)[0]
    }

    fn between(&self, place: f64, now: i64) -> f32 {
        let below = place.floor();
        let first = below as i64 - (TAPS as i64 / 2 - 1);
        let weights = between(table(), place - below);
        self.slice(first, first + TAPS as i64, now)
            .iter()
            .zip(&weights)
            .map(|(x, weight)| x * weight)
            .sum()
    }
}
