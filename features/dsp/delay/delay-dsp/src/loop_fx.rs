//! What happens to a repeat on its way round: between the machine's own
//! loop and what it records again ([`LoopFx::record`]), the same for every
//! machine. In order: what comes back is crossed between the sides and
//! turned over ([`Settings::cross`], [`Settings::invert`]), the input is
//! added, and the sum is filtered ([`crate::loop_filter`]), smeared,
//! shifted, held under the level it saturates at, and recorded. So the
//! first repeat has been through it once, and the `n`th `n` times.
//!
//! With everything at its neutral setting the chain doesn't come here at
//! all ([`LoopFx::active`]). Nothing here allocates after
//! [`LoopFx::new`] and [`LoopFx::set_rate`].

use delay::filters::{BANDS, Band, Routing};
use dsp_core::audio::delay_line::DelayLine;
use dsp_core::audio::smoothing::ParamSmoother;
use pitch_dsp::spectral::SpectralShifter;

use crate::loop_filter::Bank;
use crate::smear::Smear;

/// Where the loop starts to saturate, and what it never passes.
const KNEE: f64 = 0.8;
pub const CEILING: f64 = 1.2;
/// What a frozen loop never passes: where the machines clamp their own.
const HELD_TOP: f64 = 1.5;
/// The shifter's frame, samples at 48 kHz: short enough for a repeat's
/// attack, long enough for a bass note. Its sound is a frame late.
const FRAME: usize = 2048;
/// How late the shifter makes a repeat, ms (at 48 kHz: at another rate the
/// frame is the nearest power of two).
pub const LATE_MS: f64 = FRAME as f64 / 48.0;
/// Below this the input is silent (−60 dB): a noisy preamp still is.
const SILENT: f64 = 1e-3;
/// Above this a loop that doesn't fade is ringing by itself (−60 dB), if
/// it's also this many times what the input's noise reaches: noise builds
/// up in a long loop, and that's no ringing.
const RINGING: f64 = 1e-3;
const OVER_NOISE: f64 = 20.0;

/// Straight through below the knee, held under [`CEILING`] above it.
#[inline]
#[must_use]
pub fn saturate(x: f64) -> f64 {
    let over = x.abs() - KNEE;
    if over <= 0.0 {
        return x;
    }
    let room = CEILING - KNEE;
    (room.mul_add((over / room).tanh(), KNEE)).copysign(x)
}

/// The pitch ratio of `semitones`.
#[must_use]
pub fn ratio(semitones: f64) -> f64 {
    (semitones / 12.0).exp2()
}

/// What the loop does. [`Default`] is nothing: today's loop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub bands: [Band; BANDS],
    pub routing: Routing,
    /// Fade out a loop that rings by itself once its input is silent.
    pub auto_mute: bool,
    /// How much of what comes back to a side is the other side's: 0 its
    /// own, 1 only the other's.
    pub cross: f64,
    /// Turn what comes back over, left and right.
    pub invert: [bool; 2],
    /// Only the other side's comes back, and freezing keeps it so.
    pub ping_pong: bool,
    /// The loop is pushed past what it can hold (feedback over the
    /// machine's own top): keep the saturation on.
    pub pushed: bool,
    /// How much of a repeat is smeared (0 to 1), and the smear's size.
    pub diffusion: f64,
    pub diffusion_size: f64,
    /// Semitones each trip round shifts by.
    pub pitch: f64,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            bands: core::array::from_fn(Band::new),
            routing: Routing::Serial,
            auto_mute: false,
            cross: 0.0,
            invert: [false; 2],
            ping_pong: false,
            pushed: false,
            diffusion: 0.0,
            diffusion_size: 0.5,
            pitch: 0.0,
        }
    }
}

impl Settings {
    fn neutral(&self) -> bool {
        !(self.pushed
            || self.auto_mute
            || self.ping_pong
            || self.cross > 0.0
            || self.invert.contains(&true)
            || self.diffusion > 0.0
            || self.pitch != 0.0
            || self.bands.iter().any(|b| b.on))
    }

    /// Whether the two sides' loops differ, so that a machine with one
    /// loop for both sides (drum, multi-tap, spectral) has to run two.
    #[must_use]
    pub fn sides_differ(&self) -> bool {
        self.ping_pong
            || self.cross > 0.0
            || self.invert[0] != self.invert[1]
            || self
                .bands
                .iter()
                .any(|b| b.on && (self.routing == Routing::PerChannel || b.pan != 0.0))
    }
}

/// A shifter at `rate`, its frame [`FRAME`] long.
fn shifter(rate: f64) -> SpectralShifter {
    let mut shifter = SpectralShifter::with_max_frame(SpectralShifter::frame_for(FRAME, rate));
    shifter.fft_size = FRAME;
    shifter.update(rate);
    shifter
}

/// A smear and a pitch shift, faded in when they're used: in the loop, or
/// after the delay. Once one has faded out, what it held is forgotten.
pub struct Colour {
    smear: Smear,
    shifter: SpectralShifter,
    /// How much of each is heard.
    smeared: ParamSmoother,
    shifted: ParamSmoother,
    /// Whether a shift is asked for, and the samples the shifter has been
    /// given since it was: heard once its frames hold nothing but sound.
    shift: bool,
    fed: usize,
    right: bool,
    rate: f64,
}

impl Colour {
    #[must_use]
    pub fn new(right: bool) -> Colour {
        let mut colour = Colour {
            smear: Smear::new(right, 48_000.0),
            shifter: shifter(48_000.0),
            smeared: ParamSmoother::new(0.0),
            shifted: ParamSmoother::new(0.0),
            shift: false,
            fed: 0,
            right,
            rate: 48_000.0,
        };
        colour.set_times();
        colour
    }

    fn set_times(&mut self) {
        // The smear's lines take longer to fill than the shift's fade.
        for (smoother, ms) in [(&mut self.smeared, 25.0), (&mut self.shifted, 8.0)] {
            smoother.set_time_ms(ms, self.rate);
            smoother.set_epsilon(1e-4);
        }
    }

    /// Smear `diffusion` of it at `size`, and shift it by `pitch`
    /// semitones. Allocates only when `rate` changes.
    pub fn set(&mut self, diffusion: f64, size: f64, pitch: f64, rate: f64) {
        if (self.rate - rate).abs() > 1e-9 {
            self.rate = rate;
            self.shifter = shifter(rate);
            self.smear = Smear::new(self.right, rate);
            self.fed = 0;
            self.set_times();
        }
        let off = self.smeared.value() == 0.0 && self.smeared.target() == 0.0;
        self.smear.set_size(size, !off);
        if off && diffusion > 0.0 {
            // Start from clear lines, the sound fading in.
            self.smear.forget();
        }
        self.smeared.set_target(diffusion.clamp(0.0, 1.0));
        self.shift = pitch != 0.0;
        if self.shift {
            self.shifter.speed = ratio(pitch);
        } else {
            self.shifted.set_target(0.0);
        }
    }

    /// How late the shift is, samples.
    #[must_use]
    pub fn latency(&self) -> usize {
        self.shifter.latency()
    }

    /// Whether the shift is heard (or fading in).
    #[must_use]
    pub fn shifting(&self) -> bool {
        self.shifted.target() > 0.0
    }

    /// Samples until everything a frame overlaps is sound.
    fn full(&self) -> usize {
        self.shifter.latency().saturating_mul(2)
    }

    #[must_use]
    pub fn active(&self) -> bool {
        self.shift || self.fed > 0 || [&self.smeared, &self.shifted].iter().any(|s| s.value() > 0.0 || s.target() > 0.0)
    }

    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        let mut y = x;
        if self.smeared.value() > 0.0 || self.smeared.target() > 0.0 {
            let amount = self.smeared.tick();
            y += amount * (self.smear.tick(y) - y);
        }
        if self.shift || self.fed > 0 {
            let shifted = self.shifter.tick(y);
            self.fed = self.fed.saturating_add(1).min(self.full());
            if self.shift && self.fed == self.full() {
                self.shifted.set_target(1.0);
            }
            let amount = self.shifted.tick();
            y += amount * (shifted - y);
            if !self.shift && amount == 0.0 {
                self.shifter.reset();
                self.fed = 0;
            }
        }
        y
    }

    /// Forget what's ringing, and be where it's set.
    pub fn reset(&mut self) {
        self.smear.reset();
        self.shifter.reset();
        // Nothing sounded before: silence is all a frame can hold.
        self.fed = if self.shift { self.full() } else { 0 };
        self.shifted.set_immediate(if self.shift { 1.0 } else { 0.0 });
        let target = self.smeared.target();
        self.smeared.set_immediate(target);
    }
}

/// `now`, one step of `step` nearer `to`.
#[inline]
fn toward(now: f64, to: f64, step: f64) -> f64 {
    if (to - now).abs() <= step {
        to
    } else {
        now + step.copysign(to - now)
    }
}

/// Listens for a loop that rings by itself: its input silent, and its peak
/// no lower than a while ago. One for both sides, which hear each other: a
/// ping-pong's far side has no input of its own.
struct Listener {
    left: u32,
    quiet: bool,
    /// The loudest of the loop and of its input this window, and the loop's
    /// in the last.
    peak: f64,
    noise: f64,
    before: f64,
    muted: bool,
    gain: f64,
}

impl Listener {
    const fn new() -> Listener {
        Listener {
            left: 0,
            quiet: false,
            peak: 0.0,
            noise: 0.0,
            before: 0.0,
            muted: false,
            gain: 1.0,
        }
    }

    /// Hear one sample: the louder side's input, and what came of it. Looks
    /// every `window` samples.
    #[inline]
    fn hear(&mut self, input: f64, out: f64, window: u32) {
        if input > SILENT {
            self.quiet = false;
            self.muted = false;
        }
        self.peak = self.peak.max(out);
        self.noise = self.noise.max(input);
        if self.left == 0 {
            // Two whole windows of silence, and it hasn't fallen between them.
            if self.quiet && self.before > RINGING && self.peak >= self.before * 0.99 && self.peak > self.noise * OVER_NOISE {
                self.muted = true;
            }
            self.before = if self.quiet { self.peak } else { 0.0 };
            self.quiet = true;
            (self.peak, self.noise) = (0.0, 0.0);
            self.left = window;
        }
        self.left -= 1;
    }

    /// Hear nothing, and start over afterwards.
    #[inline]
    fn rest(&mut self) {
        *self = Listener {
            gain: self.gain,
            ..Listener::new()
        };
    }

    /// One sample nearer shut or open: out over 50 ms, back in 5.
    #[inline]
    fn fade(&mut self, rate: f64) {
        self.gain = if self.muted {
            toward(self.gain, 0.0, 1.0 / (0.05 * rate))
        } else {
            toward(self.gain, 1.0, 1.0 / (0.005 * rate))
        };
    }
}

struct Side {
    filters: Bank,
    colour: Colour,
    /// What a frozen loop records: unfiltered, but as late as the shifter
    /// makes the rest, so its length stays.
    held: DelayLine,
    sign: f64,
    /// What the machine read off its line this sample, as loud as it was
    /// recorded.
    raw: f64,
}

/// The loop's own effects, for both sides.
pub struct LoopFx {
    settings: Settings,
    rate: f64,
    sides: [Side; 2],
    listener: Listener,
    /// The louder side's input and loop, this sample.
    heard: [f64; 2],
    cross: f64,
    /// How far a frozen loop crosses over whole.
    bounce: f64,
    /// How far the saturation is in.
    pressed: f64,
    /// One sample's step of the cross, the signs and the saturation.
    step: f64,
    freeze: f64,
    /// Each side's read of a sample ago.
    raws: [f64; 2],
    /// How late the loop makes a repeat, samples.
    late: f64,
    /// How long the listener listens at a time, samples.
    window: u32,
    active: bool,
}

impl Default for LoopFx {
    fn default() -> LoopFx {
        LoopFx::new()
    }
}

impl LoopFx {
    #[must_use]
    pub fn new() -> LoopFx {
        LoopFx {
            settings: Settings::default(),
            rate: 48_000.0,
            sides: [0, 1].map(|ch| Side {
                filters: Bank::new(ch),
                colour: Colour::new(ch == 1),
                held: DelayLine::new(FRAME + 8),
                sign: 1.0,
                raw: 0.0,
            }),
            listener: Listener::new(),
            heard: [0.0; 2],
            cross: 0.0,
            bounce: 0.0,
            pressed: 0.0,
            step: 1.0 / (0.005 * 48_000.0),
            freeze: 0.0,
            raws: [0.0; 2],
            late: 0.0,
            window: 24_000,
            active: false,
        }
    }

    /// Set what the loop does, at `rate`, for a delay whose longest trip
    /// round is `longest_ms`. Allocates only when `rate` changes.
    pub fn set(&mut self, settings: &Settings, rate: f64, longest_ms: f64) {
        self.window = dsp_core::num::f64_to_index((longest_ms * 2.0).max(200.0) * 0.001 * rate).min(1 << 30) as u32;
        let retuned = (self.rate - rate).abs() > 1e-9;
        if self.settings == *settings && !retuned {
            return;
        }
        self.settings = *settings;
        self.rate = rate;
        self.step = 1.0 / (0.005 * rate);
        for side in &mut self.sides {
            side.filters.set(&settings.bands, settings.routing, rate);
            side.colour.set(settings.diffusion, settings.diffusion_size, settings.pitch, rate);
            if retuned {
                side.held = DelayLine::new(side.colour.latency().saturating_add(8));
            }
        }
        self.active = true;
    }

    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Whether the loop needs [`record`](Self::record): something is set,
    /// or still fading out. Asked once a block, `frozen` while the loop is
    /// held or being let go: its length stays what it was till then.
    pub fn active(&mut self, frozen: bool) -> bool {
        if self.active && self.settings.neutral() {
            let still = self.cross == 0.0
                && self.pressed == 0.0
                && self.listener.gain == 1.0
                && self
                    .sides
                    .iter()
                    .all(|s| !s.filters.active() && !s.colour.active() && s.sign == 1.0);
            if still {
                self.active = false;
            }
        }
        if !frozen {
            let colour = &self.sides[0].colour;
            self.late = if colour.shifting() {
                dsp_core::num::count_to_f64(colour.latency())
            } else {
                0.0
            };
        }
        self.active
    }

    /// How much the loop smears or shifts (0 to 1).
    #[must_use]
    pub fn coloured(&self) -> f64 {
        self.sides
            .iter()
            .map(|s| s.colour.smeared.value().max(s.colour.shifted.value()))
            .fold(0.0, f64::max)
    }

    /// How late the loop makes a repeat, samples: the shifter's frame.
    #[must_use]
    pub fn latency(&self) -> f64 {
        self.late
    }

    /// Once a sample, before the sides' [`record`](Self::record): how far
    /// the loop is frozen (0 to 1).
    #[inline]
    pub fn begin(&mut self, freeze: f64) {
        let ping_pong = if self.settings.ping_pong { 1.0 } else { 0.0 };
        self.freeze = freeze;
        self.raws = [self.sides[0].raw, self.sides[1].raw];
        self.cross = toward(
            self.cross,
            if self.settings.ping_pong { 1.0 } else { self.settings.cross },
            self.step,
        );
        self.bounce = toward(self.bounce, ping_pong, self.step);
        self.pressed = toward(self.pressed, if self.settings.neutral() { 0.0 } else { 1.0 }, self.step);
        for (side, invert) in self.sides.iter_mut().zip(self.settings.invert) {
            side.sign = toward(side.sign, if invert { -1.0 } else { 1.0 }, 2.0 * self.step);
        }
        if self.settings.auto_mute && freeze <= 0.0 {
            self.listener.hear(self.heard[0], self.heard[1], self.window);
        } else {
            // A frozen loop doesn't fall, and isn't ringing.
            self.listener.rest();
        }
        self.listener.fade(self.rate);
        self.heard = [0.0; 2];
    }

    /// What side `ch` records: `input`, what came back on this side (`own`)
    /// and on the other (`other`), and what the machine read off its line
    /// before its feedback and filters (`raw`), which is what a frozen loop
    /// records.
    #[inline]
    pub fn record(&mut self, ch: usize, input: f64, own: f64, other: f64, raw: f64) -> f64 {
        let side = &mut self.sides[ch];
        let x = input + side.sign * self.cross.mul_add(other - own, own);
        let mut y = side.colour.tick(side.filters.tick(x));
        let [heard_in, heard_out] = &mut self.heard;
        *heard_in = heard_in.max(input.abs());
        *heard_out = heard_out.max(y.abs());
        y *= self.listener.gain;
        if self.pressed > 0.0 {
            y += self.pressed * (saturate(y) - y);
        }
        // A frozen loop keeps to its own side (or, ping-pong, to the
        // other's) and the right way up: it has to come back as it was. And
        // nothing presses its peaks, or every trip would wear it away.
        side.raw = raw.clamp(-HELD_TOP, HELD_TOP);
        let kept = input + self.bounce.mul_add(self.raws[1 - ch] - side.raw, side.raw);
        side.held.write(kept);
        if self.freeze > 0.0 {
            let held = if self.late > 0.0 { side.held.read_cubic(self.late) } else { kept };
            y += self.freeze * (held - y);
        }
        y
    }

    /// Forget what's ringing, and be where it's set.
    pub fn reset(&mut self) {
        self.bounce = if self.settings.ping_pong { 1.0 } else { 0.0 };
        self.cross = if self.settings.ping_pong { 1.0 } else { self.settings.cross };
        self.pressed = if self.settings.neutral() { 0.0 } else { 1.0 };
        self.listener = Listener::new();
        self.heard = [0.0; 2];
        self.raws = [0.0; 2];
        for (side, invert) in self.sides.iter_mut().zip(self.settings.invert) {
            side.filters.reset();
            side.colour.reset();
            side.held.clear();
            side.raw = 0.0;
            side.sign = if invert { -1.0 } else { 1.0 };
        }
        self.active = true;
    }
}
