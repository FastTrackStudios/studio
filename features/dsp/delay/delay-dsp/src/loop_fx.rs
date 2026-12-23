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
use crate::modulation::Diffuser;

/// Where the loop starts to saturate, and what it never passes.
const KNEE: f64 = 0.8;
pub const CEILING: f64 = 1.2;
/// The shifter's frame, samples at 48 kHz: short enough for a repeat's
/// attack, long enough for a bass note. Its sound is a frame late.
const FRAME: usize = 2048;
/// How late the shifter makes a repeat, ms (at 48 kHz: at another rate the
/// frame is the nearest power of two).
pub const LATE_MS: f64 = FRAME as f64 / 48.0;
/// Below this the input is silent (−80 dB).
const SILENT: f64 = 1e-4;
/// Above this a loop that doesn't fade is ringing by itself (−60 dB).
const RINGING: f64 = 1e-3;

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
            || self.bands.iter().any(|b| b.on && (self.routing == Routing::PerChannel || b.pan != 0.0))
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
/// after the delay.
pub struct Colour {
    diffuser: Diffuser,
    shifter: SpectralShifter,
    smear: ParamSmoother,
    shifted: ParamSmoother,
    right: bool,
    rate: f64,
    size: f64,
}

impl Colour {
    #[must_use]
    pub fn new(right: bool) -> Colour {
        let mut colour = Colour {
            diffuser: Diffuser::new(48_000.0, right),
            shifter: shifter(48_000.0),
            smear: ParamSmoother::new(0.0),
            shifted: ParamSmoother::new(0.0),
            right,
            rate: 0.0,
            size: -1.0,
        };
        colour.set(0.0, 0.5, 0.0, 48_000.0);
        colour
    }

    /// Smear `diffusion` of it at `size`, and shift it by `pitch`
    /// semitones. Allocates only when `rate` changes.
    pub fn set(&mut self, diffusion: f64, size: f64, pitch: f64, rate: f64) {
        let retuned = (self.rate - rate).abs() > 1e-9;
        if retuned {
            self.rate = rate;
            self.shifter = shifter(rate);
            for smoother in [&mut self.smear, &mut self.shifted] {
                smoother.set_time_ms(8.0, rate);
                smoother.set_epsilon(1e-4);
            }
        }
        if retuned || (self.size - size).abs() > 1e-9 {
            self.size = size;
            self.diffuser.size = size;
            self.diffuser.smear = 0.6;
            self.diffuser.update(rate, self.right);
        }
        self.smear.set_target(diffusion.clamp(0.0, 1.0));
        if pitch != 0.0 {
            self.shifter.speed = ratio(pitch);
        }
        self.shifted.set_target(if pitch == 0.0 { 0.0 } else { 1.0 });
    }

    /// How late the shift is, samples.
    #[must_use]
    pub fn latency(&self) -> usize {
        self.shifter.latency()
    }

    #[must_use]
    pub fn active(&self) -> bool {
        [&self.smear, &self.shifted].iter().any(|s| s.value() > 0.0 || s.target() > 0.0)
    }

    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        let mut y = x;
        if self.smear.value() > 0.0 || self.smear.target() > 0.0 {
            let amount = self.smear.tick();
            y += amount * (self.diffuser.tick(y) - y);
        }
        if self.shifted.value() > 0.0 || self.shifted.target() > 0.0 {
            let amount = self.shifted.tick();
            y += amount * (self.shifter.tick(y) - y);
        }
        y
    }

    pub fn reset(&mut self) {
        self.diffuser.reset();
        self.shifter.reset();
        for smoother in [&mut self.smear, &mut self.shifted] {
            let target = smoother.target();
            smoother.set_immediate(target);
        }
    }
}

/// Listens for a loop that rings by itself: its input silent, and its peak
/// no lower than a while ago.
struct Listener {
    left: u32,
    quiet: bool,
    peak: f64,
    before: f64,
    muted: bool,
    gain: f64,
}

impl Listener {
    const fn new() -> Listener {
        Listener { left: 0, quiet: false, peak: 0.0, before: 0.0, muted: false, gain: 1.0 }
    }

    /// The loop's gain, given what went in and what came of it. Looks every
    /// `window` samples.
    #[inline]
    fn gain(&mut self, input: f64, out: f64, window: u32, rate: f64) -> f64 {
        if input.abs() > SILENT {
            self.quiet = false;
            self.muted = false;
        }
        self.peak = self.peak.max(out.abs());
        if self.left == 0 {
            // Two whole windows of silence, and it hasn't fallen between them.
            if self.quiet && self.before > RINGING && self.peak >= self.before * 0.99 {
                self.muted = true;
            }
            self.before = if self.quiet { self.peak } else { 0.0 };
            self.quiet = true;
            self.peak = 0.0;
            self.left = window;
        }
        self.left -= 1;
        // Out over 50 ms, back in 5.
        if self.muted {
            self.gain = (self.gain - 1.0 / (0.05 * rate)).max(0.0);
        } else {
            self.gain = (self.gain + 1.0 / (0.005 * rate)).min(1.0);
        }
        self.gain
    }
}

struct Side {
    filters: Bank,
    colour: Colour,
    /// What a frozen loop records: unfiltered, but as late as the shifter
    /// makes the rest, so its length stays.
    held: DelayLine,
    listener: Listener,
    sign: f64,
}

/// The loop's own effects, for both sides.
pub struct LoopFx {
    settings: Settings,
    rate: f64,
    sides: [Side; 2],
    cross: f64,
    /// One sample's step of the cross and the signs.
    step: f64,
    freeze: f64,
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
                listener: Listener::new(),
                sign: 1.0,
            }),
            cross: 0.0,
            step: 1.0 / (0.005 * 48_000.0),
            freeze: 0.0,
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
            if !self.active {
                // Nothing of the loop sounded: start where it's set.
                side.listener = Listener::new();
            }
        }
        self.active = true;
    }

    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Whether the loop needs [`record`](Self::record): something is set,
    /// or still fading out. Asked once a block.
    pub fn active(&mut self) -> bool {
        if self.active && self.settings.neutral() {
            let still = self.cross == 0.0
                && self.sides.iter().all(|s| !s.filters.active() && !s.colour.active() && s.sign == 1.0 && s.listener.gain == 1.0);
            if still {
                self.active = false;
            }
        }
        self.active
    }

    /// How late the loop makes a repeat, samples: the shifter's frame.
    #[must_use]
    pub fn latency(&self) -> f64 {
        if self.settings.pitch == 0.0 { 0.0 } else { dsp_core::num::count_to_f64(self.sides[0].colour.latency()) }
    }

    /// Once a sample, before the sides' [`record`](Self::record): how far
    /// the loop is frozen (0 to 1).
    #[inline]
    pub fn begin(&mut self, freeze: f64) {
        self.freeze = freeze;
        // A frozen loop keeps to its own side (or, ping-pong, to the
        // other's) and the right way up: it has to come back as it was.
        let pinned = if self.settings.ping_pong { 1.0 } else { 0.0 };
        let frozen = freeze > 0.0;
        let cross = if frozen || self.settings.ping_pong { pinned } else { self.settings.cross };
        let toward = |now: f64, to: f64, step: f64| if (to - now).abs() <= step { to } else { now + step.copysign(to - now) };
        self.cross = toward(self.cross, cross, self.step);
        for (side, invert) in self.sides.iter_mut().zip(self.settings.invert) {
            side.sign = toward(side.sign, if invert && !frozen { -1.0 } else { 1.0 }, 2.0 * self.step);
        }
    }

    /// What side `ch` records: `input`, and what came back on this side
    /// (`own`) and on the other (`other`).
    #[inline]
    pub fn record(&mut self, ch: usize, input: f64, own: f64, other: f64) -> f64 {
        let cross = self.cross;
        let late = self.latency();
        let side = &mut self.sides[ch];
        let back = side.sign * cross.mul_add(other - own, own);
        let x = input + back;
        let mut y = side.colour.tick(side.filters.tick(x));
        if self.settings.auto_mute {
            let gain = side.listener.gain(input, y, self.window, self.rate);
            if self.freeze <= 0.0 {
                y *= gain;
            }
        }
        if late > 0.0 || self.freeze > 0.0 {
            side.held.write(x);
            if self.freeze > 0.0 {
                let held = if late > 0.0 { side.held.read_cubic(late) } else { x };
                y += self.freeze * (held - y);
            }
        }
        // Frozen, nothing pushes the loop, and pressing its peaks down once
        // a trip would wear it away.
        let pressed = saturate(y);
        self.freeze.mul_add(y - pressed, pressed)
    }

    /// Forget what's ringing, and be where it's set.
    pub fn reset(&mut self) {
        self.cross = if self.settings.ping_pong { 1.0 } else { self.settings.cross };
        for (side, invert) in self.sides.iter_mut().zip(self.settings.invert) {
            side.filters.reset();
            side.colour.reset();
            side.held.clear();
            side.listener = Listener::new();
            side.sign = if invert { -1.0 } else { 1.0 };
        }
        self.active = true;
    }
}
