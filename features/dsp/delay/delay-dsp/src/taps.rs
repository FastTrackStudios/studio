//! The placed taps: up to [`PLACED`] more repeats, each at a share of the
//! delay's time with a level and a pan of its own, and the level and pan of
//! the machine's own. They read a line that holds what the machine records,
//! so they come again on every trip round, but without the machine's voice:
//! a tape's wobble is on its own repeat, not on the taps beside it.

use dsp_core::audio::delay_line::DelayLine;
use dsp_core::audio::smoothing::ParamSmoother;
use dsp_core::num;

/// How many taps there are besides the machine's own.
pub const PLACED: usize = 15;
/// The longest a tap waits, ms (the machines' longest time, and room).
const LONGEST_MS: f64 = 2_600.0;

/// As good as written forever: the lines are cleared.
const CLEAR: f64 = 1e15;

/// One tap as it's placed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub on: bool,
    /// Its time, as a share of the delay's (0 to 1).
    pub share: f64,
    pub level: f64,
    /// −1 left, 1 right.
    pub pan: f64,
}

impl Placed {
    pub const OFF: Placed = Placed {
        on: false,
        share: 0.5,
        level: 1.0,
        pan: 0.0,
    };
}

/// What each side gets of each side: `[left of left, left of right, right
/// of left, right of right]`, at `level` panned to `pan`. The middle leaves
/// both sides as they are; toward an end the two are gathered into one, so
/// nothing is lost.
#[must_use]
pub fn matrix(level: f64, pan: f64) -> [f64; 4] {
    let pan = pan.clamp(-1.0, 1.0);
    let (left, right) = crate::pan_gains(pan);
    let gathered = pan.abs() * 0.5;
    let own = 1.0 - gathered;
    [left * own, left * gathered, right * gathered, right * own].map(|g| g * level)
}

struct Tap {
    share: ParamSmoother,
    wanted: [f64; 4],
    now: [f64; 4],
}

/// The line the taps read, and the taps.
pub struct Taps {
    pub on: bool,
    pub main: Placed,
    pub placed: [Placed; PLACED],
    lines: [DelayLine; 2],
    taps: [Tap; PLACED],
    own: Tap,
    /// The delay's time each side, gliding as a machine's does, samples.
    times: [ParamSmoother; 2],
    /// How long the lines have been written since they held something old,
    /// samples; cleared, they hold nothing old ([`CLEAR`]).
    written: f64,
    /// Whether the next sample is the first: it begins at its time, not
    /// gliding to it from the last one.
    first: bool,
    rate: f64,
    glide: f64,
}

impl Default for Taps {
    fn default() -> Taps {
        Taps::new()
    }
}

impl Taps {
    #[must_use]
    pub fn new() -> Taps {
        let tap = |_| Tap {
            share: ParamSmoother::new(0.5),
            wanted: [0.0; 4],
            now: [0.0; 4],
        };
        Taps {
            on: false,
            main: Placed {
                on: true,
                share: 1.0,
                level: 1.0,
                pan: 0.0,
            },
            placed: [Placed::OFF; PLACED],
            lines: [0, 1].map(|_| DelayLine::new(16)),
            taps: core::array::from_fn(tap),
            own: Tap {
                share: ParamSmoother::new(1.0),
                wanted: matrix(1.0, 0.0),
                now: matrix(1.0, 0.0),
            },
            times: [0, 1].map(|_| ParamSmoother::new(0.0)),
            written: CLEAR,
            first: true,
            rate: 0.0,
            glide: 1.0,
        }
    }

    /// Take the taps as they're placed, at `rate`. Allocates only when
    /// `rate` grows.
    pub fn update(&mut self, rate: f64) {
        if (self.rate - rate).abs() > 1e-9 {
            self.rate = rate;
            self.glide = 1.0 - (-1.0 / (0.005 * rate)).exp();
            let length = num::f64_to_index(LONGEST_MS * 0.001 * rate).saturating_add(8);
            for line in &mut self.lines {
                if line.len() < length {
                    *line = DelayLine::new(length);
                } else {
                    line.clear();
                }
            }
            for time in &mut self.times {
                time.set_time(0.15, rate);
            }
            for tap in &mut self.taps {
                tap.share.set_time(0.05, rate);
                tap.share.set_epsilon(1e-5);
            }
            self.written = CLEAR;
            self.first = true;
        }
        for (tap, placed) in self.taps.iter_mut().zip(&self.placed) {
            tap.wanted = if self.on && placed.on {
                matrix(placed.level, placed.pan)
            } else {
                [0.0; 4]
            };
            tap.share.set_target(placed.share.clamp(0.0, 1.0));
            if tap.now == [0.0; 4] {
                tap.share.set_immediate(placed.share.clamp(0.0, 1.0));
            }
        }
        self.own.wanted = if self.on {
            matrix(self.main.level, self.main.pan)
        } else {
            matrix(1.0, 0.0)
        };
    }

    /// Whether [`tick`](Self::tick) does anything.
    #[must_use]
    pub fn active(&self) -> bool {
        self.on || self.own.now != self.own.wanted || self.taps.iter().any(|t| t.now != [0.0; 4])
    }

    /// Be at the delay's `times` (ms) at once.
    pub fn jump(&mut self, ch: usize, time_ms: f64) {
        self.times[ch].set_immediate(time_ms * 0.001 * self.rate);
    }

    /// Nothing is being written: what the lines hold is old.
    pub fn rest(&mut self) {
        self.written = 0.0;
        self.first = true;
    }

    /// The machine's sound and the taps: `laid` is what the machine
    /// recorded this sample, `wet` what it plays, `time_ms` the delay's time
    /// each side, `passes` each side's gain while that jumps.
    #[inline]
    pub fn tick(&mut self, laid: [f64; 2], wet: [f64; 2], time_ms: [f64; 2], passes: [f64; 2]) -> [f64; 2] {
        let mut out = self.own.pass(wet, self.glide);
        if core::mem::take(&mut self.first) {
            self.jump(0, time_ms[0]);
            self.jump(1, time_ms[1]);
        }
        let mut times = [0.0; 2];
        for ((line, x), ((smoother, time), ms)) in self
            .lines
            .iter_mut()
            .zip(laid)
            .zip(self.times.iter_mut().zip(&mut times).zip(time_ms))
        {
            line.write(x);
            smoother.set_target(ms * 0.001 * self.rate);
            *time = smoother.tick();
        }
        self.written += 1.0;
        let longest = num::count_to_f64(self.lines[0].len()) - 4.0;
        for tap in &mut self.taps {
            if tap.now == [0.0; 4] && tap.wanted == [0.0; 4] {
                continue;
            }
            let share = tap.share.tick();
            let mut x = [0.0; 2];
            for (((x, line), time), pass) in x.iter_mut().zip(&self.lines).zip(times).zip(passes) {
                // Read once what was just written is the newest: a tap at 0
                // is the sound itself.
                let at = (time * share).clamp(1.0, longest);
                let known = ((self.written - at) / 64.0).clamp(0.0, 1.0);
                *x = line.read_cubic(at) * known * pass;
            }
            let y = tap.pass(x, self.glide);
            out = [out[0] + y[0], out[1] + y[1]];
        }
        out
    }

    pub fn reset(&mut self) {
        for line in &mut self.lines {
            line.clear();
        }
        for tap in self.taps.iter_mut().chain([&mut self.own]) {
            tap.now = tap.wanted;
            let share = tap.share.target();
            tap.share.set_immediate(share);
        }
        self.written = CLEAR;
        self.first = true;
    }
}

impl Tap {
    #[inline]
    fn pass(&mut self, x: [f64; 2], glide: f64) -> [f64; 2] {
        for (now, wanted) in self.now.iter_mut().zip(self.wanted) {
            let left = wanted - *now;
            *now = if left.abs() < 1e-5 { wanted } else { glide.mul_add(left, *now) };
        }
        let [ll, lr, rl, rr] = self.now;
        [ll.mul_add(x[0], lr * x[1]), rl.mul_add(x[0], rr * x[1])]
    }
}
